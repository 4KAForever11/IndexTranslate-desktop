"""批量任务执行器：串行消费单元，边翻边落库。

设计要点
- 每个单元完成后立刻写 SQLite，所以进程被杀掉后重启还能从断点继续；
- 图片不在解析阶段预读，直到真正消费该单元时才压缩成 Base64，然后立即释放；
- 走 `TranslationPipeline`，因此限流、缓存、429 降级对批量同样生效；
- 暂停 = 不再取下一个单元（当前单元会跑完），停止 = 取消当前请求并回到 pending。
"""

from __future__ import annotations

from collections import deque
import threading
from pathlib import Path
from typing import Any

from PyQt6.QtCore import QThread, pyqtSignal

from ..config import LONG_MODEL, settings
from ..image_utils import prepare_image
from ..http_client import ResponseHandle
from ..models import EngineError, TranslateRequest
from ..parsers import Guard
from ..parsers.base import (
    STATUS_DONE,
    STATUS_FAILED,
    STATUS_PAUSED,
    STATUS_PENDING,
    STATUS_RUNNING,
    STATUS_SKIPPED,
    TranslationUnit,
)
from ..pipeline import get_pipeline
from .job_db import BatchJobDB

SUBTITLE_HINT = "这是视频字幕台词，译文要简短口语化、尽量一行说完，不要添加解释或换行。"


class BatchJobRunner(QThread):
    """单线程串行队列（并发交给底座限流器处理，这里不再叠加线程）。"""

    unitUpdated = pyqtSignal(str, int, str, str)  # job_id, unit_index, status, text
    pdfDelta = pyqtSignal(str, int, str)
    jobProgress = pyqtSignal(str, int, int, int)  # job_id, done, failed, total
    jobStarted = pyqtSignal(str)
    jobFinished = pyqtSignal(str)
    jobFailed = pyqtSignal(str, str)
    notice = pyqtSignal(str)

    def __init__(self, db: BatchJobDB, parent=None) -> None:
        super().__init__(parent)
        self._db = db
        self._queue: deque[tuple[str, set[int] | None]] = deque()
        self._abort_job = threading.Event()
        self._stop = threading.Event()
        self._resume = threading.Event()
        self._resume.set()
        self._cancel = threading.Event()
        self._unit_lock = threading.Lock()
        self._active = None
        self._handle = None
        self.finished.connect(self._restart_if_queued)
        self._current_job = ""

    # -------------------------------------------------------------- public API
    def enqueue(self, job_id: str, indices: set[int] | None = None) -> None:
        """把任务排进队列；线程会在后台自动开始处理。"""
        with self._unit_lock:
            self._stop.clear()
            self._queue.append((job_id, indices))
        if not self.isRunning():
            self.start()

    def _restart_if_queued(self):
        if not self._stop.is_set() and not self.isRunning() and self._queue:
            self.start()

    @property
    def busy(self) -> bool:
        with self._unit_lock:
            return bool(self._current_job or self._queue)

    def cancel_all(self, *, clear=False) -> None:
        """Discard queued work without waiting for the network on the GUI thread."""
        with self._unit_lock:
            self._queue.clear()
            self._abort_job.set()
            self._cancel.set()
            handle = self._handle
            self._resume.set()
            if clear:
                self._db.clear()
        if handle:
            handle.cancel()

    def remove(self, job_id: str, indices: set[int] | None = None) -> None:
        """Keep surviving unit IDs stable, even for a snapshot already being translated."""
        handle = None
        with self._unit_lock:
            if indices is None:
                self._queue = deque(entry for entry in self._queue if entry[0] != job_id)
                if self._current_job == job_id:
                    self._abort_job.set()
                self._db.delete_job(job_id)
            else:
                self._db.delete_units(job_id, indices)
            if self._active and self._active[0] == job_id and (
                indices is None or self._active[1] in indices
            ):
                self._cancel.set()
                handle = self._handle
            if not self._queue and (self._abort_job.is_set() or not self._current_job):
                self._resume.set()
        if handle:
            handle.cancel()

    def set_unit_paused(self, job_id, index, paused):
        with self._unit_lock:
            unit = self._db.unit(job_id, index)
            if not unit or unit.status in (STATUS_DONE, STATUS_SKIPPED) or (unit.status == STATUS_PAUSED) == paused:
                return False
            status = STATUS_PAUSED if paused else STATUS_PENDING
            self._db.update_unit(job_id, index, status=status, error_msg="")
            handle = None
            if paused and self._active == (job_id, index):
                self._cancel.set()
                handle = self._handle
        if handle:
            handle.cancel()
        self.unitUpdated.emit(job_id, index, status, "")
        return True

    def pause(self) -> None:
        self._resume.clear()
        self.notice.emit("已暂停：当前单元会跑完，之后不再取新单元")

    def resume(self) -> None:
        self._resume.set()

    @property
    def paused(self) -> bool:
        return not self._resume.is_set()

    @property
    def current_job(self) -> str:
        return self._current_job

    def stop(self, *, wait_ms: int = 5000) -> None:
        """取消当前请求并结束线程；未完成单元留在 pending，可继续。"""
        self._stop.set()
        self.cancel_all()
        if self.isRunning():
            self.wait(wait_ms)

    def stop_soft(self) -> None:
        """只停止后续取号，线程退出，当前单元标记回 pending。"""
        self._stop.set()
        self._resume.set()

    # ------------------------------------------------------------------- thread
    def run(self) -> None:  # noqa: D401 - QThread entry
        while not self._stop.is_set():
            with self._unit_lock:
                if not self._queue:
                    self._resume.set()
                    break
                job_id, indices = self._queue.popleft()
                self._current_job = job_id
                self._abort_job.clear()
            try:
                self._process_job(job_id, indices)
            finally:
                with self._unit_lock:
                    self._current_job = ""
                self.jobFinished.emit(job_id)

    # --------------------------------------------------------------------- jobs
    def _process_job(self, job_id: str, indices: set[int] | None = None) -> None:
        job = self._db.job(job_id)
        if not job:
            return
        pending = (self._db.pending_units(job_id) if indices is None else
                   [u for u in self._db.units(job_id) if u.unit_index in indices])
        if not pending:
            self._db.set_status(job_id, STATUS_PENDING if self._db.counts(job_id)["paused"] else "done")
            return

        self._db.set_status(job_id, STATUS_RUNNING)
        self.jobStarted.emit(job_id)
        counts = self._db.counts(job_id)
        self.jobProgress.emit(job_id, counts["done"], counts["failed"], counts["total"])

        for unit in pending:
            if self._stop.is_set():
                break
            if not self._wait_while_paused():
                break
            self._translate_unit(job, unit)
            counts = self._db.counts(job_id)
            self.jobProgress.emit(job_id, counts["done"], counts["failed"], counts["total"])

        counts = self._db.counts(job_id)
        stopped = counts["pending"] or counts["running"] or counts["paused"]
        self._db.set_status(job_id, STATUS_PENDING if stopped else "done")

    def _wait_while_paused(self) -> bool:
        """暂停时在这里等待；返回 False 表示被要求退出。"""
        while not self._resume.wait(0.05):
            if self._stop.is_set() or self._abort_job.is_set():
                return False
        return not self._stop.is_set() and not self._abort_job.is_set()

    # -------------------------------------------------------------------- units
    def _translate_unit(self, job: dict[str, Any], unit: TranslationUnit) -> None:
        job_id = str(job["job_id"])
        index = int(unit.unit_index)
        pdf = job.get("parser_id") == "pdf"
        with self._unit_lock:
            # The queue snapshot can predate a pause, resume or manual edit.
            current = self._db.unit(job_id, index)
            if not current or current.status == STATUS_PAUSED or (pdf and current.status == STATUS_DONE):
                return
            if self._stop.is_set() or self._abort_job.is_set():
                return
            self._active = (job_id, index)
            self._cancel = threading.Event()
            self._handle = ResponseHandle()
            self._db.update_unit(job_id, index, status=STATUS_RUNNING, error_msg="")
            self.unitUpdated.emit(job_id, index, STATUS_RUNNING, "")

        try:
            request = self._build_request(job, current)
            request.extra["handle"] = self._handle
            pieces: list[str] = []
            for chunk in get_pipeline().execute_stream(request, self._cancel):
                if self._cancel.is_set():
                    break
                if chunk.delta:
                    pieces.append(chunk.delta)
                    if pdf:
                        self.pdfDelta.emit(job_id, index, chunk.delta)
            text = "".join(pieces).strip()
            if self._cancel.is_set():
                raise EngineError("已取消")
            if not text:
                raise EngineError("服务没有返回译文，请稍后重试。")

            warn = ""
            mapping = unit.meta.get("mapping") or {}
            if mapping:
                invalid = [raw for token, raw in mapping.items() if text.count(token) != 1]
                text, _ = Guard.restore(text, mapping)
                if invalid:
                    warn = f"占位符可能被改动：{'、'.join(invalid)}"

            status, message = STATUS_DONE, text
        except EngineError as exc:
            status, message = STATUS_FAILED, exc.message
        except Exception as exc:  # 坏图 / 编码错误都不能拖垮整个队列
            status, message = STATUS_FAILED, f"{type(exc).__name__}: {exc}"
        with self._unit_lock:
            self._active = self._handle = None
            if self._cancel.is_set():
                current = self._db.unit(job_id, index)
                if not current or current.status != STATUS_RUNNING:
                    return
                status, message = STATUS_PENDING, ""
            if status == STATUS_DONE:
                self._db.update_unit(job_id, index, status=status, translated_text=text, warn=warn, error_msg="")
            else:
                self._db.update_unit(job_id, index, status=status, error_msg=message)
            self.unitUpdated.emit(job_id, index, status, message)

    def _build_request(self, job: dict[str, Any], unit: TranslationUnit) -> TranslateRequest:
        instruction = self._instruction_for(job, unit)
        image_b64 = None
        # 送翻的是「占位符保护后」的文本（source_text 留给展示与导出）。
        text = str(unit.meta.get("protected") or unit.source_text or "")
        if job.get("parser_id") == "pdf":
            from ..parsers.pdf_parser import pdf_limit, translation_text
            limit = pdf_limit(job.get("model"))
            if len(text) > limit:
                raise EngineError(f"本段超过 {limit:,} 字上限，请重新分段。")
            text = translation_text(text)
        if unit.is_image:
            image_b64 = self._image_payload(unit)
            text = unit.context_hint or ""
        return TranslateRequest(
            text=text,
            image_b64=image_b64,
            source_lang=str(job.get("source_lang") or "auto"),
            target_lang=str(job.get("target_lang") or "zh"),
            instruction=instruction,
            model=str(job.get("model") or settings.get("model") or ""),
            glossary_group=job.get("glossary_group"),
            use_cache=not unit.warn,
            stream=job.get("parser_id") == "pdf" or job.get("model") == LONG_MODEL,
            scene="document",
            extra={"timeout": float(settings.get("timeout", 120) or 120)},
        )

    @staticmethod
    def _instruction_for(job: dict[str, Any], unit: TranslationUnit) -> str:
        parts: list[str] = []
        if job.get("parser_id") == "subtitle":
            parts.append(SUBTITLE_HINT)
        if unit.context_hint and not unit.is_image:
            parts.append(unit.context_hint)
        mapping = unit.meta.get("mapping") or {}
        if mapping:
            parts.append(Guard.hint_for(mapping))
            if unit.warn:
                parts.append("上次占位符校验失败。以下标记必须各出现且仅出现一次，"
                             "保留括号、大小写和编号，输出前逐个核对，只返回译文：" + " ".join(mapping))
        return "\n".join(p for p in parts if p).strip()

    @staticmethod
    def _image_payload(unit: TranslationUnit) -> str:
        path = Path(str(unit.image_path or ""))
        if not path.exists():
            raise EngineError(f"图片不存在：{path.name}")
        try:
            payload = prepare_image(str(path))
        except Exception as exc:
            raise EngineError(f"图片读取失败：{path.name}（{exc}）") from exc
        data_url = payload.data_url
        del payload  # 尽快释放内存
        if not data_url:
            raise EngineError(f"图片读取失败：{path.name}")
        return data_url


__all__ = ["BatchJobRunner", "SUBTITLE_HINT"]
