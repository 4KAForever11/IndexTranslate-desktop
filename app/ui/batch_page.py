"""批量工作台：统一任务队列 + 可插拔解析器。

三块区域：
- 左侧任务列表（每个文件 / 每批图片 = 一个任务，带进度与成功失败数，重启后自动恢复）
- 右上工具栏（源/目标语言、模型、术语分组、输出模式、开始 / 暂停 / 导出）
- 右下单元表（位置 / 原文 / 译文 / 状态，可筛选、可双击改译文、可单独重试）
"""

from __future__ import annotations

from collections import Counter
from pathlib import Path

from PyQt6.QtCore import QSize, Qt, QThread, pyqtSignal
from PyQt6.QtGui import QColor, QImageReader, QPainter, QPixmap
from PyQt6.QtWidgets import (
    QAbstractItemView,
    QFileDialog,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QSizePolicy,
    QTableWidgetItem,
    QVBoxLayout,
    QWidget,
)
from qfluentwidgets import (
    ComboBox,
    FluentIcon,
    InfoBar,
    InfoBarPosition,
    MessageBox,
    MessageBoxBase,
    PlainTextEdit,
    PrimaryPushButton,
    PushButton,
    SmoothScrollArea,
    TitleLabel,
    TogglePushButton,
    ToolButton,
)

from ..core import settings
from ..core.batch import BatchJobDB, BatchJobRunner
from ..core.config import DEFAULT_MODEL, LONG_MODEL, MODEL_IDS, data_dir, model_label
from ..core.parsers.pdf_parser import PDF_ID, PDF_MIN_VERSION, needs_pdf_update, pdf_limit
from ..core.glossary_db import DEFAULT_GROUP
from ..core.i18n import t as tr
from ..core.parsers.image_batch_parser import export_review, read_review
from ..core.languages import source_languages, target_languages
from ..core.parsers import (
    Guard,
    STATUS_TEXT,
    parser_by_id,
    parser_for,
    group_paths,
    supported_extensions,
)
from ..core.parsers.base import (
    STATUS_DONE,
    STATUS_FAILED,
    STATUS_PENDING,
    STATUS_PAUSED,
    STATUS_RUNNING,
    STATUS_SKIPPED,
    TranslationUnit,
)
from .theme import Card, Divider, MutedLabel, PageWidget, TextLabel, colors

EXPORT_MODES = [("bilingual", "双语对照"), ("monolingual", "仅译文")]
FILTERS = [("all", "全部"), ("failed", "失败"), ("warn", "占位符告警")]
_ALIGN_LEFT = Qt.AlignmentFlag.AlignLeft | Qt.AlignmentFlag.AlignVCenter
_FILE_FILTER = "可翻译文件 (" + " ".join(f"*{ext}" for ext in supported_extensions()) + ");;所有文件 (*.*)"


class JobCard(Card):
    """左侧任务卡片。"""

    clicked = pyqtSignal(str)

    def __init__(self, job: dict, counts: dict, parent=None) -> None:
        super().__init__(parent, radius=8)
        self.job_id = str(job["job_id"])
        self._selected = False
        self._counts = counts
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        layout = QVBoxLayout(self)
        layout.setContentsMargins(14, 10, 12, 10)
        layout.setSpacing(3)

        self.title_label = TextLabel(str(job.get("title") or "未命名"), size=13, bold=True)
        self.title_label.setWordWrap(False)
        layout.addWidget(self.title_label)

        parser = parser_by_id(str(job.get("parser_id") or ""))
        parser_name = parser.display_name if parser else str(job.get("parser_id") or "")
        self.meta_label = MutedLabel(f"{parser_name} · {job.get('source_lang')} → {job.get('target_lang')}", size=11)
        layout.addWidget(self.meta_label)

        self.progress_label = MutedLabel("", size=11)
        layout.addWidget(self.progress_label)
        self.set_counts(counts)

    def set_counts(self, counts: dict) -> None:
        self._counts = counts
        total = int(counts.get("total") or 0)
        done = int(counts.get("done") or 0)
        failed = int(counts.get("failed") or 0)
        text = f"{done}/{total}"
        if failed:
            text += f" · 失败 {failed}"
        self.progress_label.setText(text)
        self.progress_label.setStyleSheet(
            f"color: {colors()['danger']};" if failed else ""
        )

    def set_selected(self, selected: bool) -> None:
        self._selected = bool(selected)
        self.update()

    def paintEvent(self, event) -> None:  # noqa: N802 - Qt naming
        super().paintEvent(event)
        if not self._selected:
            return
        painter = QPainter(self)
        painter.setRenderHint(QPainter.RenderHint.Antialiasing)
        painter.setPen(Qt.PenStyle.NoPen)
        painter.setBrush(QColor(colors()["accent"]))
        painter.drawRoundedRect(0, 8, 3, self.height() - 16, 1.5, 1.5)
        painter.end()

    def mousePressEvent(self, event) -> None:  # noqa: N802
        if event.button() == Qt.MouseButton.LeftButton:
            self.clicked.emit(self.job_id)
        super().mousePressEvent(event)


class ReviewDrawer(Card):
    retry = pyqtSignal(int)

    def __init__(self, parent):
        super().__init__(parent, radius=8)
        self.units = []
        self.index = 0
        outer = QVBoxLayout(self)
        bar = QHBoxLayout()
        self.previous = ToolButton(FluentIcon.LEFT_ARROW)
        self.next = ToolButton(FluentIcon.RIGHT_ARROW)
        self.previous.setToolTip(tr("review.previous"))
        self.next.setToolTip(tr("review.next"))
        self.name = TextLabel("", size=12, bold=True)
        self.name.setSizePolicy(QSizePolicy.Policy.Ignored, QSizePolicy.Policy.Preferred)
        self.name.setTextFormat(Qt.TextFormat.PlainText)
        self.retry_one = PushButton(FluentIcon.SYNC, tr("review.retry"))
        bar.addWidget(self.previous)
        bar.addWidget(self.next)
        bar.addWidget(self.name, 1)
        bar.addWidget(self.retry_one)
        outer.addLayout(bar)
        body = QHBoxLayout()
        self.preview = QLabel()
        self.preview.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self.preview.setSizePolicy(QSizePolicy.Policy.Ignored, QSizePolicy.Policy.Ignored)
        self.result = PlainTextEdit()
        self.result.setReadOnly(True)
        body.addWidget(self.preview, 1)
        body.addWidget(self.result, 1)
        outer.addLayout(body, 1)
        self.previous.clicked.connect(lambda: self.display(self.index - 1))
        self.next.clicked.connect(lambda: self.display(self.index + 1))
        self.retry_one.clicked.connect(lambda: self.retry.emit(self.units[self.index].unit_index))
        self.hide()

    def display(self, index: int, *, reload_image=True):
        if not self.units:
            return
        self.index = max(0, min(index, len(self.units) - 1))
        unit = self.units[self.index]
        self.previous.setEnabled(self.index > 0)
        self.next.setEnabled(self.index + 1 < len(self.units))
        self.retry_one.setVisible(unit.status == STATUS_FAILED)
        self.name.setText(f"{self.index + 1}/{len(self.units)}  {unit.location}")
        self.name.setToolTip(str(unit.image_path))
        self.result.setPlainText(unit.error_msg or unit.translated_text or STATUS_TEXT.get(unit.status, ""))
        if reload_image:
            reader = QImageReader(str(unit.image_path))
            reader.setAutoTransform(True)
            if reader.size().isValid():
                if max(reader.size().width(), reader.size().height()) > 1400:
                    reader.setScaledSize(reader.size().scaled(QSize(1400, 1400), Qt.AspectRatioMode.KeepAspectRatio))
            self._image = QPixmap.fromImage(reader.read())
            self._fit()

    def _fit(self):
        if self._image.isNull():
            self.preview.setText(tr("review.unavailable"))
        else:
            self.preview.setPixmap(self._image.scaled(
                self.preview.size(), Qt.AspectRatioMode.KeepAspectRatio, Qt.TransformationMode.SmoothTransformation))

    def resizeEvent(self, event):
        super().resizeEvent(event)
        if hasattr(self, "_image"):
            self._fit()


class PdfImport(QThread):
    parsed = pyqtSignal(object, object, object)
    error = pyqtSignal(str)

    def __init__(self, client, files, options, parent):
        super().__init__(parent)
        self.client, self.files, self.options = client, files, options

    def run(self):
        for path in self.files:
            if self.isInterruptionRequested():
                break
            try:
                units = parser_by_id("pdf").parse([path], client=self.client, model=self.options["model"])
                self.parsed.emit(path, units, self.options)
            except Exception as exc:
                self.error.emit(f"{path.name} · {exc}")


class BatchPage(PageWidget):
    changed = pyqtSignal()
    pdfStatus = pyqtSignal(str)
    pdfAdded = pyqtSignal(str)
    pdfFinished = pyqtSignal()

    def __init__(self, parent=None) -> None:
        super().__init__(parent)
        self.db = BatchJobDB(Path(data_dir()) / "jobs.db")
        self.resplit = self.db.split_old_pdfs()
        self.runner = BatchJobRunner(self.db, self)
        self._cards: dict[str, JobCard] = {}
        self._jobs: dict[str, dict] = {}
        self._counts: dict[str, dict] = {}
        self._selected = ""
        self._filter = "all"
        self._units: list[TranslationUnit] = []
        self._loading = False
        self._pdf_worker = None
        self._build_ui()
        self._connect_runner()
        self.setAcceptDrops(True)
        self.reload_jobs()

    # --------------------------------------------------------------------- UI
    def _build_ui(self) -> None:
        outer = QVBoxLayout(self)
        outer.setContentsMargins(24, 20, 24, 18)
        outer.setSpacing(12)

        header = QHBoxLayout()
        header.setSpacing(10)
        header.addWidget(TitleLabel("批量工作台"))
        self.count_label = MutedLabel("队列为空", size=12)
        header.addWidget(self.count_label)
        header.addStretch(1)
        self.add_button = PushButton(FluentIcon.ADD, "添加文件")
        self.add_folder_button = PushButton(FluentIcon.FOLDER, "添加文件夹")
        self.clear_button = PushButton(FluentIcon.BROOM, "清空")
        for button in (self.add_button, self.add_folder_button, self.clear_button):
            header.addWidget(button)
        outer.addLayout(header)

        subtitle = MutedLabel(
            "拖入多张截图或 PDF / SRT / MD / TXT / JSON 文档，每个文件（或一批图片）成为一个任务，"
            "边翻边存盘，中途退出也能接着翻；代码块与占位符会原样保留。",
            size=12,
        )
        subtitle.setWordWrap(True)
        outer.addWidget(subtitle)

        self.toolbar = self._build_toolbar()
        outer.addWidget(self.toolbar)

        body = QHBoxLayout()
        body.setSpacing(12)

        left = QVBoxLayout()
        left.setSpacing(8)
        jobs_header = QHBoxLayout()
        jobs_header.addWidget(MutedLabel("任务", size=12))
        jobs_header.addStretch()
        self.remove_button = PushButton(FluentIcon.DELETE, "移除任务")
        self.remove_button.clicked.connect(self.remove_job)
        jobs_header.addWidget(self.remove_button)
        left.addLayout(jobs_header)
        self.job_area = SmoothScrollArea()
        self.job_area.setWidgetResizable(True)
        self.job_area.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        self.job_area.setFrameShape(SmoothScrollArea.Shape.NoFrame)
        self.job_area.setStyleSheet("SmoothScrollArea { background: transparent; }")
        self.job_area.setFixedWidth(240)
        self.job_host = QWidget()
        self.job_host.setStyleSheet("background: transparent;")
        self.job_layout = QVBoxLayout(self.job_host)
        self.job_layout.setContentsMargins(0, 0, 6, 0)
        self.job_layout.setSpacing(8)
        self.job_layout.addStretch(1)
        self.job_area.setWidget(self.job_host)
        left.addWidget(self.job_area, 1)
        self.empty_jobs = MutedLabel("还没有任务，\n先添加或拖入文件。", size=12)
        self.empty_jobs.setAlignment(Qt.AlignmentFlag.AlignCenter)
        left.addWidget(self.empty_jobs)
        body.addLayout(left)

        right = QVBoxLayout()
        right.setSpacing(8)
        filters = QHBoxLayout()
        filters.setSpacing(6)
        self.filter_buttons: dict[str, TogglePushButton] = {}
        for key, label in FILTERS:
            button = TogglePushButton(label)
            button.setFixedHeight(28)
            button.clicked.connect(lambda _checked=False, k=key: self._set_filter(k))
            self.filter_buttons[key] = button
            filters.addWidget(button)
        self.filter_buttons["all"].setChecked(True)
        filters.addStretch(1)
        self.remove_units_button = PushButton("移除选段")
        self.remove_units_button.setToolTip("从当前文档移除选中的分段（可多选）")
        self.remove_units_button.clicked.connect(self.remove_units)
        filters.addWidget(self.remove_units_button)
        self.review_button = TogglePushButton(tr("review.open"))
        self.review_button.clicked.connect(self._toggle_review)
        self.import_button = PushButton(tr("review.import"))
        self.import_button.clicked.connect(self._import_review)
        self.warn_button = PushButton(FluentIcon.SYNC, tr("review.warnings"))
        self.warn_button.clicked.connect(self._retry_warnings)
        for button in (self.review_button, self.import_button, self.warn_button):
            filters.addWidget(button)
        right.addLayout(filters)

        self.table = self._build_table()
        self.table.itemSelectionChanged.connect(self._selection_changed)
        right.addWidget(self.table, 1)
        self.drawer = ReviewDrawer(self)
        self.drawer.retry.connect(lambda index: self._retry({index}))
        right.addWidget(self.drawer, 1)
        self.unit_state = MutedLabel("", size=11)
        self.unit_state.setWordWrap(True)
        right.addWidget(self.unit_state)
        body.addLayout(right, 1)
        outer.addLayout(body, 1)

    def _build_toolbar(self) -> Card:
        """两行布局：窄窗口（默认 1180、最小 960）下也不会互相挤压。"""
        card = Card(radius=8)
        outer = QVBoxLayout(card)
        outer.setContentsMargins(14, 10, 14, 10)
        outer.setSpacing(8)

        row = QHBoxLayout()
        row.setSpacing(10)
        row.addWidget(MutedLabel("源语言", size=12))
        self.src_combo = self._combo(128)
        for code, name in source_languages():
            self.src_combo.addItem(name, userData=code)
        row.addWidget(self.src_combo)

        row.addWidget(MutedLabel("目标语言", size=12))
        self.tgt_combo = self._combo(128)
        for code, name in target_languages():
            self.tgt_combo.addItem(name, userData=code)
        row.addWidget(self.tgt_combo)

        row.addWidget(MutedLabel("模型", size=12))
        self.model_combo = self._combo(110)
        for model_id in MODEL_IDS:
            self.model_combo.addItem(model_label(model_id), userData=model_id)
        row.addWidget(self.model_combo)
        row.addStretch(1)
        outer.addLayout(row)

        actions = QHBoxLayout()
        actions.setSpacing(10)
        actions.addWidget(MutedLabel("术语", size=12))
        self.glossary_combo = self._combo(108)
        self.glossary_combo.addItem("不使用", userData=None)
        self.glossary_combo.addItem("全部术语", userData="*")
        actions.addWidget(self.glossary_combo)

        actions.addWidget(MutedLabel("输出", size=12))
        self.export_combo = self._combo(104)
        for code, label in EXPORT_MODES:
            self.export_combo.addItem(label, userData=code)
        actions.addWidget(self.export_combo)

        actions.addStretch(1)
        self.start_button = PrimaryPushButton("开始翻译")
        self.start_button.setFixedWidth(90)
        self.pause_button = PushButton("暂停")
        self.pause_button.setFixedWidth(62)
        self.stop_button = PushButton("终止")
        self.stop_button.setFixedWidth(62)
        self.stop_button.setToolTip("终止整个队列，保留已完成的译文")
        self.pause_button.setEnabled(False)
        self.retry_button = PushButton(FluentIcon.SYNC, "重试失败")
        self.retry_button.setToolTip("仅重试当前任务中失败的单元")
        self.retry_button.setFixedWidth(104)
        self.export_button = PushButton(FluentIcon.SAVE, "导出")
        self.export_button.setFixedWidth(88)
        for button in (self.start_button, self.pause_button, self.stop_button, self.retry_button, self.export_button):
            actions.addWidget(button)
        outer.addLayout(actions)

        self.add_button.clicked.connect(self.pick_files)
        self.add_folder_button.clicked.connect(self.pick_folder)
        self.clear_button.clicked.connect(self.clear)
        self.start_button.clicked.connect(self.start)
        self.pause_button.clicked.connect(self.toggle_pause)
        self.stop_button.clicked.connect(self.stop_queue)
        self.retry_button.clicked.connect(self.retry_failed)
        self.export_button.clicked.connect(self.export)
        self.src_combo.currentIndexChanged.connect(self._on_lang_changed)
        self.tgt_combo.currentIndexChanged.connect(self._on_lang_changed)
        self.model_combo.currentIndexChanged.connect(self._on_lang_changed)
        self._load_choices()
        return card

    @staticmethod
    def _combo(width: int) -> ComboBox:
        combo = ComboBox()
        combo.setFixedWidth(width)
        return combo

    def _build_table(self):
        try:
            from qfluentwidgets import TableWidget as _Table
        except ImportError:  # pragma: no cover
            from PyQt6.QtWidgets import QTableWidget as _Table  # type: ignore

        table = _Table(self)
        table.setColumnCount(5)
        table.setHorizontalHeaderLabels(["位置", "原文 / 图片", "译文", "状态", "分段"])
        for column in range(5):
            item = table.horizontalHeaderItem(column)
            if item is not None:
                item.setTextAlignment(_ALIGN_LEFT)
        table.verticalHeader().setVisible(False)
        table.setSelectionBehavior(QAbstractItemView.SelectionBehavior.SelectRows)
        table.setSelectionMode(QAbstractItemView.SelectionMode.ExtendedSelection)
        table.setEditTriggers(QAbstractItemView.EditTrigger.NoEditTriggers)
        if hasattr(table, "setBorderRadius"):
            table.setBorderRadius(10)
        table.setWordWrap(False)
        table.setAlternatingRowColors(False)
        table.verticalHeader().setDefaultSectionSize(38)
        head = table.horizontalHeader()
        head.setFixedHeight(38)
        head.setSectionResizeMode(0, QHeaderView.ResizeMode.Fixed)
        head.setSectionResizeMode(1, QHeaderView.ResizeMode.Stretch)
        head.setSectionResizeMode(2, QHeaderView.ResizeMode.Stretch)
        head.setSectionResizeMode(3, QHeaderView.ResizeMode.Fixed)
        table.setColumnWidth(0, 170)
        table.setColumnWidth(3, 92)
        head.setSectionResizeMode(4, QHeaderView.ResizeMode.Fixed)
        table.setColumnWidth(4, 56)
        table.cellDoubleClicked.connect(self._edit_translation)
        return table

    # ------------------------------------------------------------------ choices
    def _load_choices(self) -> None:
        self._select_data(self.src_combo, str(settings.get("source_lang", "auto")))
        self._select_data(self.tgt_combo, str(settings.get("target_lang", "zh")))
        self._select_data(self.model_combo, str(settings.get("model", "")))
        self._select_data(self.export_combo, str(settings.get("batch_export", "bilingual")))
        group = settings.get("glossary_group", DEFAULT_GROUP)
        if self.glossary_combo.findData(group) < 0 and group:
            self.glossary_combo.addItem(str(group), userData=group)
        self._select_data(self.glossary_combo, group if settings.get("use_glossary", True) else None)

    def reload_glossary_groups(self, groups: list[str]) -> None:
        current = self.glossary_combo.currentData()
        self.glossary_combo.blockSignals(True)
        self.glossary_combo.clear()
        self.glossary_combo.addItem("不使用", userData=None)
        self.glossary_combo.addItem("全部术语", userData="*")
        for name in groups:
            self.glossary_combo.addItem(str(name), userData=str(name))
        self.glossary_combo.blockSignals(False)
        self._select_data(self.glossary_combo, current)

    @staticmethod
    def _select_data(combo: ComboBox, value) -> None:
        index = combo.findData(value)
        if index >= 0:
            combo.blockSignals(True)
            combo.setCurrentIndex(index)
            combo.blockSignals(False)

    def _on_lang_changed(self, _index: int = 0) -> None:
        settings.set("batch_export", str(self.export_combo.currentData() or "bilingual"))
        settings.save()

    # -------------------------------------------------------------------- jobs
    def reload_jobs(self) -> None:
        self._jobs = {str(job["job_id"]): job for job in self.db.jobs()}
        self._counts = {job_id: self.db.counts(job_id) for job_id in self._jobs}
        if self._selected not in self._jobs:
            self._selected = next(iter(self._jobs), "")
        self._render_jobs()
        self._load_units()
        self._refresh_actions()

    def _render_jobs(self) -> None:
        while self.job_layout.count() > 1:
            item = self.job_layout.takeAt(0)
            widget = item.widget()
            if widget is not None:
                widget.deleteLater()
        self._cards.clear()
        for job_id, job in self._jobs.items():
            card = JobCard(job, self._counts.get(job_id, {}), self.job_host)
            card.clicked.connect(self.select_job)
            card.set_selected(job_id == self._selected)
            self.job_layout.insertWidget(self.job_layout.count() - 1, card)
            self._cards[job_id] = card
        self.empty_jobs.setVisible(not self._jobs)
        self.job_area.setVisible(bool(self._jobs))
        self._update_count_label()

    def _update_count_label(self) -> None:
        total = len(self._jobs)
        if not total:
            self.count_label.setText("队列为空")
            return
        unfinished = sum(
            1
            for job_id in self._jobs
            if self._counts.get(job_id, {}).get("total", 0)
            > self._counts.get(job_id, {}).get("done", 0)
        )
        self.count_label.setText(f"共 {total} 个任务 · {unfinished} 个未完成")

    def select_job(self, job_id: str) -> None:
        if job_id not in self._jobs:
            return
        self._selected = job_id
        for key, card in self._cards.items():
            card.set_selected(key == job_id)
        self._load_units()
        self._refresh_actions()

    def add_paths(self, paths) -> int:
        files: list[Path] = []
        for raw in paths:
            path = Path(raw)
            if path.is_dir():
                try:
                    files.extend(sorted(p for p in path.iterdir() if p.is_file()))
                except OSError as exc:
                    self._error(f"无法读取文件夹 {path.name}：{exc}")
            elif path.is_file():
                files.append(path)
        groups = group_paths(files)
        if not groups:
            self._warn("没有可翻译的文件", "支持的类型：" + " ".join(supported_extensions()))
            return 0

        added = 0
        for parser, group_files in groups:
            title = group_files[0].name if len(group_files) == 1 else f"{len(group_files)} 张图片"
            model = self.model_combo.currentData()
            if parser.parser_id == "pdf":
                continue
            if parser.parser_id == "image_batch" and model == LONG_MODEL:
                self._warn("图片不支持长文模型", "本组图片将使用 35B 模型。")
                model = DEFAULT_MODEL
            try:
                units = (parser.parse(group_files, model=model) if parser.parser_id == "markdown"
                         else parser.parse(group_files))
            except Exception as exc:  # 解析失败也要留痕，而不是静默丢掉
                self._error(f"{title} 解析失败：{exc}")
                continue
            if not units:
                continue
            job_id = self.db.create_job(
                title=title,
                parser_id=parser.parser_id,
                files=group_files,
                source_lang=str(self.src_combo.currentData() or "auto"),
                target_lang=str(self.tgt_combo.currentData() or "zh"),
                model=str(model or ""),
                glossary_group=self.glossary_combo.currentData(),
                export_mode=str(self.export_combo.currentData() or "bilingual"),
            )
            self.db.add_units(job_id, units)
            added += 1
            self._selected = job_id

        if added:
            self.reload_jobs()
            self.changed.emit()
        pdfs = [files[0] for parser, files in groups if parser.parser_id == "pdf"]
        if pdfs and self.import_pdfs(pdfs, self.src_combo.currentData(), self.tgt_combo.currentData(),
                                     self.model_combo.currentData()):
            added += len(pdfs)
        return added

    def import_pdfs(self, paths, source, target, model):
        runtime = getattr(self.window(), "extensions", None)
        if needs_pdf_update(runtime):
            self._pdf_status(f"请在扩展中心将「PDF 双语对照」更新至 {PDF_MIN_VERSION} 或更高版本，修复中文路径和正文乱码。")
            return False
        client = runtime.client(PDF_ID) if runtime else None
        if not client or self._pdf_worker is not None:
            self._pdf_status("正在读取 PDF" if client else "请在扩展中心安装并启用「PDF 双语对照」。")
            return False
        options = dict(source_lang=source, target_lang=target, model=model,
                       glossary_group=self.glossary_combo.currentData())
        worker = PdfImport(client, paths, options, self)
        self._pdf_worker = worker
        self._pdf_errors = []
        worker.parsed.connect(self._pdf_parsed)
        worker.error.connect(self._pdf_error)
        worker.finished.connect(self._pdf_finished)
        self._pdf_status(f"正在提取 {len(paths)} 份 PDF 的正文…")
        self._refresh_actions()
        worker.start()
        return True

    def _pdf_status(self, message):
        self.unit_state.setText(message)
        self.pdfStatus.emit(message)

    def _pdf_error(self, message):
        self._pdf_errors.append(message)
        self._pdf_status(message)

    def _pdf_parsed(self, path, units, options):
        job_id = self.db.create_job(title=path.name, files=[path], parser_id="pdf", **options)
        self.db.add_units(job_id, units)
        self._selected = job_id
        self.reload_jobs()
        self.changed.emit()
        self.pdfAdded.emit(job_id)
        limit = pdf_limit(options["model"])
        if len(units) > 1 or len(units[0].source_text) == limit:
            self.show_pdf_limit(limit, len(units))

    def show_pdf_limit(self, limit, count):
        message = f"每段上限 {limit:,} 字，已自动分为 {count} 段。" if count > 1 else f"本段已达到 {limit:,} 字上限。"
        InfoBar.info(title="PDF 分段提醒", content=message, duration=4500,
                     position=InfoBarPosition.BOTTOM_RIGHT, parent=self.window())

    def _pdf_finished(self):
        self._pdf_worker.deleteLater()
        self._pdf_worker = None
        self._refresh_actions()
        self.pdfFinished.emit()
        if self._pdf_errors:
            self._pdf_status(f"{len(self._pdf_errors)} 份导入失败 · {self._pdf_errors[0]}")

    def pick_files(self) -> None:
        paths, _ = QFileDialog.getOpenFileNames(
            self, "选择要翻译的文件", str(settings.get("batch_last_dir", "") or ""), _FILE_FILTER
        )
        if not paths:
            return
        settings.set("batch_last_dir", str(Path(paths[0]).parent))
        settings.save()
        self.add_paths(paths)

    def pick_folder(self) -> None:
        folder = QFileDialog.getExistingDirectory(
            self, "选择文件夹", str(settings.get("batch_last_dir", "") or "")
        )
        if not folder:
            return
        settings.set("batch_last_dir", folder)
        settings.save()
        if not self.add_paths([folder]):
            self._warn("没有可翻译的文件", "该文件夹里没有受支持的文件。")

    def stop_queue(self) -> None:
        self.runner.cancel_all()
        self._refresh_actions()
        self.unit_state.setText("已终止队列，已完成的译文保留。")

    def clear(self) -> None:
        if not self._jobs or not MessageBox(
            "清空全部任务", f"将终止队列并删除全部 {len(self._jobs)} 个任务及其译文。不会删除源文件。", self.window()
        ).exec():
            return
        self.runner.cancel_all(clear=True)
        self._selected = ""
        self.reload_jobs()
        self.changed.emit()

    def remove_job(self) -> None:
        job_id = self._selected
        if job_id and MessageBox(
            "移除任务", f"删除「{self._jobs[job_id]['title']}」及其译文？其他任务和源文件不受影响。", self.window()
        ).exec():
            self.runner.remove(job_id)
            self.reload_jobs()
            self.changed.emit()

    def _selection_changed(self) -> None:
        self.remove_units_button.setEnabled(self.table.selectionModel().hasSelection())

    def remove_units(self) -> None:
        job_id = self._selected
        if self._jobs.get(job_id, {}).get("parser_id") != "markdown":
            return
        visible = self._visible_units()
        indices = {visible[item.row()].unit_index for item in self.table.selectionModel().selectedRows()}
        if not indices:
            return
        if len(indices) == len(self._units):
            self.remove_job()
            return
        if MessageBox("移除选段", f"移除选中的 {len(indices)} 段及其译文？导出时将省略这些段落，源文件不变。", self.window()).exec():
            self.runner.remove(job_id, indices)
            self.table.clearSelection()
            self.reload_jobs()
            self.changed.emit()

    # --------------------------------------------------------------------- run
    def start(self, *, only=None) -> None:
        if not self._jobs:
            self._warn("队列为空", "先添加要翻译的文件。")
            return
        queued = 0
        for job_id, job in self._jobs.items():
            if only and job_id != only:
                continue
            pending = self.db.pending_units(job_id)
            if not pending:
                continue
            self.db.set_status(job_id, STATUS_PENDING)
            self.runner.enqueue(job_id)
            queued += 1
        if not queued:
            if any(self.db.counts(j)["paused"] for j in self._jobs if not only or j == only):
                self._warn("分段已暂停", "点击分段旁的继续按钮恢复翻译。")
                return
            self._warn("已经全部完成", "如需重翻，先点「重试失败」，或清空后重新添加。")
            return
        self._refresh_actions()
        self.unit_state.setText(f"已排入 {queued} 个任务")

    def toggle_pause(self) -> None:
        if self.runner.paused:
            self.runner.resume()
            self.pause_button.setText("暂停")
            self.unit_state.setText("已继续")
        else:
            self.runner.pause()
            self.pause_button.setText("继续")
            self.unit_state.setText("已暂停（当前单元会跑完）")

    def retry_failed(self) -> None:
        target = self._selected or ""
        if not target:
            self._warn("没有选中的任务", "先在左边选一个任务。")
            return
        indices = {u.unit_index for u in self.db.failed_units(target)}
        if not indices:
            self._warn("没有失败的单元", "当前任务没有失败条目。")
            return
        self._retry(indices)

    def _retry_warnings(self):
        self._retry({u.unit_index for u in self._units if u.warn and u.meta.get("mapping")})

    def _retry(self, indices):
        if not indices or self.runner.busy:
            return
        self.runner.enqueue(self._selected, indices)
        self._refresh_actions()

    # ------------------------------------------------------------------ runner
    def _connect_runner(self) -> None:
        self.runner.unitUpdated.connect(self._on_unit_updated)
        self.runner.jobProgress.connect(self._on_job_progress)
        self.runner.jobFinished.connect(self._on_job_finished)
        self.runner.finished.connect(self._refresh_actions)
        self.runner.notice.connect(self.unit_state.setText)

    def _on_unit_updated(self, job_id: str, index: int, status: str, text: str) -> None:
        if job_id != self._selected:
            return
        for row, unit in enumerate(self._units):
            if unit.unit_index != index:
                continue
            self._units[row] = self.db.unit(job_id, index) or unit
            if self._filter == "all":
                self._fill_row(row, self._units[row])
            else:
                self._render_units()
            if self.review_button.isChecked() and self.drawer.index == row:
                self.drawer.display(row, reload_image=False)
            break
        self._update_unit_state()

    def _on_job_progress(self, job_id: str, done: int, failed: int, total: int) -> None:
        if job_id not in self._jobs or total != self._counts[job_id]["total"]:
            return
        self._counts[job_id] = {
            **self._counts.get(job_id, {}),
            "total": total,
            "done": done,
            "failed": failed,
        }
        card = self._cards.get(job_id)
        if card is not None:
            card.set_counts(self._counts[job_id])
        self._update_count_label()
        self._update_unit_state()

    def _on_job_finished(self, job_id: str) -> None:
        job = self.db.job(job_id)
        if not job:
            self._refresh_actions()
            return
        self._jobs[job_id] = job
        self._counts[job_id] = self.db.counts(job_id)
        card = self._cards.get(job_id)
        if card is not None:
            card.set_counts(self._counts[job_id])
        if job_id == self._selected:
            self._load_units()
        self._update_count_label()
        self._refresh_actions()

    # ------------------------------------------------------------------- units
    def _load_units(self) -> None:
        self.table.clearSelection()
        self._units = self.db.units(self._selected) if self._selected else []
        if getattr(self, "_drawer_job", None) != self._selected:
            self._drawer_job = self._selected
            self.review_button.setChecked(False)
            self.drawer.index = 0
            self._toggle_review(False)
        self.drawer.units = self._units
        if self.review_button.isChecked():
            self.drawer.display(self.drawer.index)
        self._render_units()

    def _toggle_review(self, checked):
        self.drawer.setVisible(checked)
        self.table.setVisible(not checked)
        for key, button in self.filter_buttons.items():
            button.setVisible(not checked and (key != "warn" or not self._is_image_job()))
        if checked:
            row = self.table.currentRow()
            visible = self._visible_units()
            self.drawer.display(self._units.index(visible[row]) if 0 <= row < len(visible) else 0)
        else:
            self._set_filter("all")
            if self._is_image_job():
                self.table.selectRow(self.drawer.index)

    def _is_image_job(self):
        return self._jobs.get(self._selected, {}).get("parser_id") == "image_batch"

    def _import_review(self):
        path, _ = QFileDialog.getOpenFileName(self, tr("review.import"), "", "JSON / CSV (*.json *.csv)")
        if not path:
            return
        try:
            changes = read_review(Path(path), self._units, self._selected)
            if not changes:
                self.unit_state.setText(tr("review.unchanged"))
                return
            if not MessageBox(tr("review.import"), tr("review.confirm", n=len(changes)), self.window()).exec():
                return
            self.db.apply_review(self._selected, changes)
            self.reload_jobs()
            self.unit_state.setText(tr("review.applied", n=len(changes)))
        except Exception as exc:
            self._error(str(exc))

    def _visible_units(self) -> list[TranslationUnit]:
        if self._filter == "failed":
            return [u for u in self._units if u.status == STATUS_FAILED]
        if self._filter == "warn":
            return [u for u in self._units if u.warn]
        return self._units

    def _render_units(self) -> None:
        # Filter changes can move an unrelated segment into a previously selected row.
        self.table.clearSelection()
        visible = self._visible_units()
        self.table.setColumnHidden(4, self._jobs.get(self._selected, {}).get("parser_id") != "pdf")
        self._loading = True
        self.table.setRowCount(len(visible))
        for row, unit in enumerate(visible):
            self._fill_row(row, unit)
        self._loading = False
        self._update_unit_state()

    def _fill_row(self, row: int, unit: TranslationUnit) -> None:
        block = self.table.blockSignals(True)
        try:
            location = QTableWidgetItem(unit.location)
            location.setFlags(location.flags() & ~Qt.ItemFlag.ItemIsEditable)
            location.setTextAlignment(_ALIGN_LEFT)
            location.setToolTip(unit.location)
            self.table.setItem(row, 0, location)

            source = QTableWidgetItem(unit.preview if not unit.is_image else f"🖼 {Path(str(unit.image_path)).name}")
            source.setTextAlignment(_ALIGN_LEFT)
            source.setToolTip(unit.source_text or str(unit.image_path or ""))
            source.setFlags(source.flags() & ~Qt.ItemFlag.ItemIsEditable)
            self.table.setItem(row, 1, source)

            translated = QTableWidgetItem(unit.translated_text or "")
            translated.setTextAlignment(_ALIGN_LEFT)
            translated.setToolTip("双击可以直接修改译文")
            self.table.setItem(row, 2, translated)

            label = STATUS_TEXT.get(unit.status, unit.status)
            if unit.warn:
                label += " · 需复核"
            status_item = QTableWidgetItem(label)
            status_item.setTextAlignment(_ALIGN_LEFT)
            status_item.setFlags(status_item.flags() & ~Qt.ItemFlag.ItemIsEditable)
            if unit.status == STATUS_FAILED:
                status_item.setToolTip(unit.error_msg)
            elif unit.warn:
                status_item.setToolTip(unit.warn)
            self.table.setItem(row, 3, status_item)
            self.table.removeCellWidget(row, 4)
            if self._jobs.get(self._selected, {}).get("parser_id") == "pdf" and unit.status != STATUS_DONE:
                paused = unit.status == STATUS_PAUSED
                button = ToolButton(FluentIcon.PLAY if paused else FluentIcon.PAUSE)
                button.setToolTip("继续此段（从段首重译）" if paused else "暂停此段，其他段继续翻译")
                button.setAccessibleName("继续此段" if paused else "暂停此段")
                button.clicked.connect(lambda _, job=self._selected, i=unit.unit_index:
                                       self.toggle_segment(job, i))
                self.table.setCellWidget(row, 4, button)
        finally:
            self.table.blockSignals(block)

    def toggle_segment(self, job_id, index):
        unit = self.db.unit(job_id, index)
        if not unit:
            return
        resume = unit.status == STATUS_PAUSED
        if not self.runner.set_unit_paused(job_id, index, not resume):
            return
        if resume:
            self.runner.enqueue(job_id, {index})
        self._counts[job_id] = self.db.counts(job_id)
        self._refresh_actions()
        self.changed.emit()

    def _edit_translation(self, row, column):
        visible = self._visible_units()
        if column != 2 or not self._selected or not 0 <= row < len(visible):
            return
        job_id = self._selected
        unit = visible[row]
        if unit.status == STATUS_SKIPPED:
            return
        if self.runner.busy and unit.status not in (STATUS_DONE, STATUS_PAUSED):
            self._warn("此段在队列中", "请暂停此段或等它翻译完成后再编辑。")
            return
        dialog = MessageBoxBase(self.window())
        dialog.viewLayout.addWidget(TextLabel("修改译文", size=18, bold=True))
        dialog.viewLayout.addWidget(MutedLabel(unit.location))
        editor = PlainTextEdit(dialog)
        editor.setMinimumSize(460, 220)
        editor.setPlainText(unit.translated_text)
        dialog.viewLayout.addWidget(editor)
        dialog.yesButton.setText("保存")
        dialog.cancelButton.setText("取消")
        editor.setFocus()
        if not dialog.exec() or self._selected != job_id:
            return
        text = editor.toPlainText().strip()
        if text == unit.translated_text:
            return
        mapping = unit.meta.get("mapping") or {}
        warn = ""
        if mapping and text:
            _, restored = Guard.protect(text)
            if Counter(restored.values()) != Counter(mapping.values()) or Guard.has_tokens(text):
                warn = "占位符可能被改动：" + "、".join(mapping.values())
        self.db.update_unit(
            self._selected,
            unit.unit_index,
            translated_text=text,
            status=STATUS_DONE if text else STATUS_PENDING,
            warn=warn,
            error_msg="",
        )
        self._counts[self._selected] = self.db.counts(self._selected)
        self._units = self.db.units(self._selected)
        card = self._cards.get(self._selected)
        if card is not None:
            card.set_counts(self._counts[self._selected])
        self._update_count_label()
        self._refresh_actions()
        self._render_units()
        self.changed.emit()

    def _set_filter(self, key: str) -> None:
        self._filter = key
        for name, button in self.filter_buttons.items():
            button.setChecked(name == key)
        self._render_units()

    def _update_unit_state(self) -> None:
        if not self._units:
            self.unit_state.setText("")
            return
        done = sum(1 for u in self._units if u.status == STATUS_DONE)
        failed = sum(1 for u in self._units if u.status == STATUS_FAILED)
        paused = sum(1 for u in self._units if u.status == STATUS_PAUSED)
        warn = sum(1 for u in self._units if u.warn)
        text = f"{done}/{len(self._units)} 已完成"
        if paused:
            text += f" · {paused} 已暂停"
        if failed:
            text += f" · {failed} 失败"
        if warn:
            text += f" · {warn} 需复核"
        self.unit_state.setText(text)

    # ------------------------------------------------------------------ export
    def export(self) -> None:
        if not self._selected:
            self._warn("没有选中的任务", "先在左边选一个任务。")
            return
        job = self._jobs.get(self._selected)
        if not job:
            return
        parser = parser_by_id(str(job.get("parser_id") or ""))
        if parser is None:
            self._error("找不到对应的解析器，无法导出。")
            return
        units = self.db.units(self._selected)
        images = self._is_image_job()
        if not images and not any(u.status == STATUS_DONE for u in units):
            self._warn("没有可导出的内容", "先翻译至少一个单元。")
            return

        mode = str(self.export_combo.currentData() or "bilingual")
        files = [Path(f) for f in job.get("files") or []]
        suffix = files[0].suffix if files and not images else ".md"
        default_dir = Path(settings.get("batch_last_dir", "") or Path.home())
        stem = Path(str(job.get("title") or "导出")).stem
        default = str(default_dir / (f"{stem}-{mode}" if images else f"{stem}.{mode}{suffix}"))
        path, selected = QFileDialog.getSaveFileName(
            self, "导出翻译结果", default,
            "Markdown (*.md);;TXT (*.txt);;JSON (*.json);;CSV (*.csv)" if images else
            ("PDF (*.pdf)" if parser.parser_id == "pdf" else "所有文件 (*.*)")
        )
        if not path:
            return
        try:
            destination = Path(path)
            if images:
                formats = (".md", ".txt", ".json", ".csv")
                suffix = next((s for s in formats if "*" + s in selected), None)
                if destination.suffix.lower() not in formats:
                    destination = Path(path + (suffix or ".md"))
                elif suffix and destination.suffix.lower() != suffix:
                    destination = destination.with_suffix(suffix)
                if destination != Path(path) and destination.exists():
                    if not MessageBox("覆盖文件", f"{destination.name} 已存在，是否覆盖？", self.window()).exec():
                        return
            if images and destination.suffix.lower() in (".json", ".csv"):
                out = export_review(destination, units, self._selected)
            else:
                out = parser.export(files, units, destination, mode)
            extras = list(getattr(parser, "last_extras", []) or [])
        except Exception as exc:
            self._error(f"导出失败：{exc}")
            return
        message = f"已导出 {out.name}"
        if extras:
            message += f" + {extras[0].name}"
        self.unit_state.setText(message)

    # ------------------------------------------------------------------- misc
    def _refresh_actions(self) -> None:
        has_jobs = bool(self._jobs)
        busy = self.runner.busy
        self.clear_button.setEnabled(has_jobs)
        self.remove_button.setEnabled(bool(self._selected))
        self.remove_units_button.setVisible(self._jobs.get(self._selected, {}).get("parser_id") == "markdown")
        self._selection_changed()
        self.stop_button.setEnabled(busy)
        self.start_button.setEnabled(has_jobs and not busy and not self._pdf_worker)
        self.pause_button.setEnabled(busy)
        self.pause_button.setText("继续" if self.runner.paused and busy else "暂停")
        images = self._is_image_job()
        self.review_button.setVisible(images)
        self.import_button.setVisible(images)
        self.import_button.setEnabled(not busy)
        self.drawer.retry_one.setEnabled(not busy)
        self.warn_button.setVisible(not images and any(u.warn for u in self._units))
        self.warn_button.setEnabled(not busy)
        self.retry_button.setEnabled(bool(self._selected) and not busy)
        self.export_button.setEnabled(bool(self._selected))

    def _warn(self, title: str, content: str) -> None:
        InfoBar.warning(
            title=title, content=content, duration=2800, position=InfoBarPosition.BOTTOM_RIGHT, parent=self
        )

    def _error(self, message: str) -> None:
        InfoBar.error(
            title="操作失败", content=message, duration=4200, position=InfoBarPosition.BOTTOM_RIGHT, parent=self
        )

    # -------------------------------------------------------------------- drag
    def dragEnterEvent(self, event) -> None:  # noqa: N802
        if event.mimeData().hasUrls():
            event.acceptProposedAction()
        else:
            super().dragEnterEvent(event)

    def dropEvent(self, event) -> None:  # noqa: N802
        paths = [u.toLocalFile() for u in event.mimeData().urls() if u.isLocalFile()]
        if paths:
            event.acceptProposedAction()
            added = self.add_paths(paths)
            if added:
                self.unit_state.setText(f"已加入 {added} 个任务")
        else:
            super().dropEvent(event)

    def shutdown(self) -> None:
        if self._pdf_worker and self._pdf_worker.isRunning():
            self._pdf_worker.requestInterruption()
            self._pdf_worker.client.stop()
            self._pdf_worker.wait(4000)
        if self.runner.isRunning():
            self.runner.stop(wait_ms=4000)
        self.db.close()
