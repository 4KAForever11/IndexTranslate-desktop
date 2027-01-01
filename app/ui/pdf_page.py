"""A document view over the batch queue. The same job stays editable in BatchPage."""
from pathlib import Path
from time import monotonic

from PyQt6.QtCore import QTimer
from PyQt6.QtGui import QTextCursor
from PyQt6.QtWidgets import QFileDialog, QHBoxLayout, QVBoxLayout
from qfluentwidgets import (ComboBox, FluentIcon, PlainTextEdit, PrimaryPushButton,
                            ProgressBar, PushButton, TitleLabel)

from ..core.config import LONG_MODEL, settings
from ..core.languages import source_languages, target_languages
from ..core.parsers import STATUS_DONE, STATUS_FAILED, parser_by_id
from ..core.parsers.base import STATUS_PAUSED, STATUS_RUNNING
from ..core.parsers.pdf_parser import PDF_ID, PDF_MIN_VERSION, needs_pdf_update, pdf_limit
from .theme import MutedLabel, PageWidget, TextLabel


class PdfPage(PageWidget):
    def __init__(self, batch, parent):
        super().__init__(parent)
        self.setObjectName("pdfView")
        self.batch = batch
        self.host = parent
        self.units = []
        self._active = None
        self._stream = ""
        self._clock = QTimer(self)
        self._clock.setInterval(1000)
        self._clock.timeout.connect(self.update_status)
        self.setAcceptDrops(True)
        root = QVBoxLayout(self)
        root.setContentsMargins(24, 20, 24, 18)
        root.setSpacing(12)
        header = QHBoxLayout()
        header.addWidget(TitleLabel("PDF 长文"))
        self.model = MutedLabel(LONG_MODEL)
        header.addWidget(self.model)
        header.addStretch()
        self.extension = PushButton(FluentIcon.APPLICATION, "安装或启用 PDF 扩展")
        self.extension.clicked.connect(parent.show_extensions)
        header.addWidget(self.extension)
        self.open_button = PushButton(FluentIcon.FOLDER, "打开 PDF")
        self.open_button.clicked.connect(self.pick)
        header.addWidget(self.open_button)
        root.addLayout(header)

        tools = QHBoxLayout()
        self.jobs = ComboBox()
        self.jobs.setMinimumWidth(150)
        tools.addWidget(self.jobs, 1)
        self.source = ComboBox()
        self.target = ComboBox()
        for combo, items, key, default in (
            (self.source, source_languages(), "source_lang", "auto"),
            (self.target, target_languages(), "target_lang", "zh"),
        ):
            for code, name in items:
                combo.addItem(name, userData=code)
            combo.setFixedWidth(118)
            batch._select_data(combo, settings.get(key, default))
            if combo is self.target:
                tools.addWidget(MutedLabel("→"))
            tools.addWidget(combo)
        self.start = PrimaryPushButton(FluentIcon.PLAY, "开始翻译")
        self.start.setToolTip("翻译时将提取出的正文发送至公网翻译 API")
        self.start.clicked.connect(self.translate)
        tools.addWidget(self.start)
        root.addLayout(tools)
        self.info = MutedLabel("")
        self.info.setWordWrap(True)
        root.addWidget(self.info)
        self.progress = ProgressBar()
        root.addWidget(self.progress)
        view = QHBoxLayout()
        self.original, self.translation = PlainTextEdit(), PlainTextEdit()
        self.counter = MutedLabel("", size=12)
        self.received = MutedLabel("", size=12)
        for title, editor, label in (("原文", self.original, self.counter), ("译文", self.translation, self.received)):
            column = QVBoxLayout()
            column.addWidget(TextLabel(title))
            editor.setReadOnly(True)
            editor.setPlaceholderText("暂无文档" if editor is self.original else "等待翻译")
            column.addWidget(editor)
            column.addWidget(label)
            view.addLayout(column, 1)
        root.addLayout(view, 1)
        footer = QHBoxLayout()
        self.segments = ComboBox()
        self.segments.setMinimumWidth(145)
        footer.addWidget(self.segments, 1)
        review = PushButton(FluentIcon.TILES, "批量工作台")
        review.clicked.connect(self.review)
        footer.addWidget(review)
        self.mode = ComboBox()
        self.mode.addItem("双语对照", userData="bilingual")
        self.mode.addItem("仅译文", userData="monolingual")
        footer.addWidget(self.mode)
        self.save = PushButton(FluentIcon.SAVE, "导出 PDF")
        self.save.clicked.connect(self.export)
        footer.addWidget(self.save)
        root.addLayout(footer)
        self.jobs.currentIndexChanged.connect(self.load)
        self.segments.currentIndexChanged.connect(self.preview)
        batch.pdfAdded.connect(self.refresh)
        batch.pdfFinished.connect(self.controls)
        batch.pdfStatus.connect(self.status)
        batch.changed.connect(self.refresh)
        batch.runner.unitUpdated.connect(self.unit_changed)
        batch.runner.pdfDelta.connect(self.append_delta)
        batch.runner.jobProgress.connect(self.progress_changed)
        batch.runner.jobFinished.connect(self.progress_changed)
        batch.runner.finished.connect(self.controls)
        parent.extensions.changed.connect(self.refresh)
        self.refresh()

    def showEvent(self, event):
        super().showEvent(event)
        self.refresh()

    def status(self, message):
        self.info.setText(message)
        self.controls()

    def pick(self):
        path, _ = QFileDialog.getOpenFileName(self, "打开 PDF", "", "PDF (*.pdf)")
        if path:
            self.open_paths([Path(path)])

    def open_paths(self, paths):
        self.batch.import_pdfs(paths, self.source.currentData(), self.target.currentData(), LONG_MODEL)

    def dragEnterEvent(self, event):
        if any(url.toLocalFile().lower().endswith(".pdf") for url in event.mimeData().urls()):
            event.acceptProposedAction()

    def dropEvent(self, event):
        paths = [Path(u.toLocalFile()) for u in event.mimeData().urls()
                 if u.toLocalFile().lower().endswith(".pdf")]
        if paths:
            event.acceptProposedAction()
            self.open_paths(paths)

    def refresh(self, selected=""):
        if self._active and self._active[0] not in self.batch._jobs:
            self._clock.stop()
            self._active = None
            self._stream = ""
        selected = selected or self.jobs.currentData()
        self.jobs.blockSignals(True)
        self.jobs.clear()
        for job in self.batch.db.jobs():
            if job["parser_id"] == "pdf":
                self.jobs.addItem(job["title"], userData=job["job_id"])
        if selected:
            self.batch._select_data(self.jobs, selected)
        self.jobs.blockSignals(False)
        self.load()

    def load(self):
        job_id = self.jobs.currentData()
        job = self.batch.db.job(job_id) if job_id else None
        self.units = self.batch.db.units(job_id) if job else []
        self.model.setText(job["model"] if job else LONG_MODEL)
        same_job = self.segments.property("job") == job_id
        index = self.segments.currentIndex() if same_job else 0
        self.segments.setProperty("job", job_id)
        self.segments.blockSignals(True)
        self.segments.clear()
        for i, unit in enumerate(self.units):
            suffix = " · 已暂停" if unit.status == STATUS_PAUSED else ""
            self.segments.addItem(f"{i + 1} / {len(self.units)}   {unit.location}{suffix}")
        if self.units:
            if self._active and self._active[0] == job_id and not same_job:
                index = self._active[1]
            self.segments.setCurrentIndex(min(len(self.units) - 1, max(0, index)))
            self.batch._select_data(self.source, job["source_lang"])
            self.batch._select_data(self.target, job["target_lang"])
            done = sum(u.status == STATUS_DONE for u in self.units)
            meta = self.units[0].meta
            skipped = len(meta["empty_pages"])
            summary = (f"{meta['pages']} 页   ·   "
                       f"{sum(len(u.source_text) for u in self.units):,} 字   ·   已完成 {done}/{len(self.units)} 段")
            if skipped:
                summary += f"   ·   {skipped} 页无可提取文字"
            paused = sum(u.status == STATUS_PAUSED for u in self.units)
            if paused:
                summary += f"   ·   {paused} 段已暂停"
            if job_id in self.batch.resplit and self.isVisible():
                self.batch.resplit.discard(job_id)
                self.batch.show_pdf_limit(pdf_limit(job["model"]), len(self.units))
            self.info.setText(summary)
            self.progress.setValue(int(100 * done / len(self.units)))
        elif not self.batch._pdf_worker:
            if needs_pdf_update(self.host.extensions):
                self.info.setText(f"请更新「PDF 双语对照」至 {PDF_MIN_VERSION} 或更高版本，修复中文路径和正文乱码。")
            else:
                self.info.setText("尚未打开 PDF" if self.host.extensions.is_enabled(PDF_ID) else "PDF 双语对照扩展未启用")
        self.segments.blockSignals(False)
        self.preview()
        self.controls()

    def preview(self):
        i = self.segments.currentIndex()
        unit = self.units[i] if 0 <= i < len(self.units) else None
        self.original.setPlainText(unit.source_text if unit else "")
        live = self._active == (self.jobs.currentData(), i)
        saved = (unit.error_msg or unit.translated_text) if unit else ""
        self.translation.setPlainText(self._stream if live else saved)
        if live:
            self.translation.moveCursor(QTextCursor.MoveOperation.End)
        count = len(unit.source_text) if unit else 0
        limit = pdf_limit(self.model.text())
        self.counter.setText(f"{count:,} 字 · 上限 {limit:,}" if count <= limit else f"{count:,} 字 · 历史分段")
        self.update_status()

    def update_status(self):
        i = self.segments.currentIndex()
        unit = self.units[i] if 0 <= i < len(self.units) else None
        if self._active and self._active[0] == self.jobs.currentData():
            index = self._active[1]
            state = "正在接收译文" if self._stream else "等待首字"
            elapsed = int(monotonic() - self._started)
            self.received.setText(f"第 {index + 1} 段 · {state} · {len(self._stream):,} 字 · {elapsed} 秒")
        elif unit and unit.status == STATUS_PAUSED:
            self.received.setText("此段已暂停")
        elif unit and unit.status == STATUS_FAILED:
            self.received.setText("翻译失败")
        else:
            self.received.setText(f"{len(unit.translated_text):,} 字 · 翻译完成" if unit and unit.status == STATUS_DONE
                                  else "0 字 · 等待翻译")

    def unit_changed(self, job_id, index, status, _text):
        if self.batch._jobs.get(job_id, {}).get("parser_id") != "pdf":
            return
        if status == STATUS_RUNNING:
            self._active = (job_id, index)
            self._stream = ""
            self._started = monotonic()
            self._clock.start()
            if job_id == self.jobs.currentData():
                self.segments.setCurrentIndex(index)
                self.preview()
                self.controls()
        elif self._active == (job_id, index):
            self._clock.stop()
            self._active = None
            self._stream = ""

    def append_delta(self, job_id, index, text):
        if self._active != (job_id, index):
            return
        self._stream += text
        if job_id != self.jobs.currentData():
            return
        self.update_status()
        if index != self.segments.currentIndex():
            return
        bar = self.translation.verticalScrollBar()
        follow = bar.maximum() - bar.value() <= 2
        cursor = self.translation.textCursor()
        cursor.movePosition(QTextCursor.MoveOperation.End)
        cursor.insertText(text)
        if follow:
            bar.setValue(bar.maximum())

    def progress_changed(self, job_id, *_):
        if self.jobs.currentData() == job_id:
            self.load()
        else:
            self.controls()

    def controls(self):
        busy = self.batch.runner.busy
        loaded = bool(self.units)
        outdated = needs_pdf_update(self.host.extensions)
        ready = self.host.extensions.is_enabled(PDF_ID) and not outdated
        self.extension.setText("更新 PDF 扩展" if outdated else "安装或启用 PDF 扩展")
        self.extension.setVisible(not ready)
        self.open_button.setEnabled(ready and not self.batch._pdf_worker)
        complete = loaded and all(u.status == STATUS_DONE for u in self.units)
        self.source.setEnabled(not loaded or all(u.status in ("pending", STATUS_PAUSED) for u in self.units) and not busy)
        self.target.setEnabled(self.source.isEnabled())
        runnable = any(u.status not in (STATUS_DONE, STATUS_PAUSED) for u in self.units)
        self.start.setEnabled(runnable and not busy and not self.batch._pdf_worker)
        if complete:
            self.start.setText("翻译完成")
        elif loaded and not runnable:
            self.start.setText("已暂停")
        elif busy and self.batch.runner.current_job == self.jobs.currentData():
            self.start.setText("翻译中")
        else:
            self.start.setText("重试未完成" if any(u.status == STATUS_FAILED for u in self.units) else "开始翻译")
        self.save.setEnabled(complete)
        self.segments.setEnabled(loaded)
        self.progress.setVisible(loaded)

    def translate(self):
        job_id = self.jobs.currentData()
        if self.source.isEnabled():
            self.batch.db.set_languages(job_id, self.source.currentData(), self.target.currentData())
            self.batch.reload_jobs()
        self.batch.start(only=job_id)
        self.received.setText("已排队 · 等待首字")
        self.controls()

    def review(self):
        self.batch.select_job(self.jobs.currentData())
        self.host.switchTo(self.batch)

    def export(self):
        job = self.batch.db.job(self.jobs.currentData())
        source = Path(job["files"][0])
        mode = self.mode.currentData()
        name = source.with_suffix(f".{mode}.pdf")
        path, _ = QFileDialog.getSaveFileName(self, "导出 PDF", str(name), "PDF (*.pdf)")
        if path:
            try:
                target = parser_by_id("pdf").export([source], self.units, Path(path), mode)
                self.info.setText(f"已导出 {target.name}")
            except Exception as exc:
                self.info.setText(f"导出失败：{exc}")
