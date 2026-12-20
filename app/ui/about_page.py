"""About page: version, official channel, data folder, and the self-updater.

Settings used to carry both the 关于 and 软件更新 cards. They now live here so the
settings page stays about *behaviour* — and so there is one obvious place to
check the version / provenance of the build.
"""

from __future__ import annotations

from ..core.i18n import t as tr

import os
import sys
from pathlib import Path

from PyQt6.QtCore import Qt, QTimer, QUrl, pyqtSignal
from PyQt6.QtWidgets import (
    QHBoxLayout,
    QLabel,
    QVBoxLayout,
    QWidget,
)
from qfluentwidgets import (
    ComboBox,
    FluentIcon,
    HyperlinkButton,
    InfoBar,
    InfoBarPosition,
    PrimaryPushButton,
    ProgressBar,
    PushButton,
    SmoothScrollArea,
    SwitchButton,
    TitleLabel,
)

from ..core import settings
from ..core.config import (
    BUILD_ID,
    APP_PROJECT,
    PROJECT_GITEE_RELEASES_URL,
    PROJECT_GITEE_URL,
    PROJECT_RELEASES_URL,
    PROJECT_URL,
    SERVICE_HOME,
    VERSION,
    data_dir,
)
from ..core.updater import SOURCES
from .theme import Card, MutedLabel, PageWidget, TextLabel


def _title_label(text: str) -> QLabel:
    return TextLabel(text, size=13, bold=True)


_SOURCE_TEXT = {
    "github-api": "GitHub 接口",
    "github-manifest": "GitHub 静态清单",
    "gitee-api": "Gitee 接口",
    "gitee-manifest": "Gitee 镜像清单",
}


def _source_label(key: str) -> str:
    """把 check() 命中的来源键翻成人话，让用户看得见到底是哪个源给的答案。"""
    return _SOURCE_TEXT.get(key, key)


class AboutPage(PageWidget):
    """版本信息 + 官方渠道 + 检查更新。"""

    # 恢复默认会改动全局设置，交给 MainWindow 统一执行（它认识每个页面）。
    resetRequested = pyqtSignal()

    def __init__(self, parent=None) -> None:
        super().__init__(parent)
        self._update_worker = None
        self._download_worker = None
        self._last_status = None
        self._auto_checked = False
        self._build_ui()
        self.reload()
        # 启动 6 秒后再查（先把首屏和翻译服务热起来），只查一次。
        QTimer.singleShot(6000, self._auto_check_once)

    # --------------------------------------------------------------------- UI
    def _build_ui(self) -> None:
        outer = QVBoxLayout(self)
        outer.setContentsMargins(24, 20, 24, 12)
        outer.setSpacing(10)
        outer.addWidget(TitleLabel("关于"))

        scroll = SmoothScrollArea()
        scroll.setWidgetResizable(True)
        scroll.setFrameShape(SmoothScrollArea.Shape.NoFrame)
        scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        scroll.setStyleSheet("SmoothScrollArea { background: transparent; }")
        content = QWidget()
        content.setStyleSheet("background: transparent;")
        layout = QVBoxLayout(content)
        layout.setContentsMargins(0, 4, 6, 8)
        layout.setSpacing(14)
        scroll.setWidget(content)
        outer.addWidget(scroll, 1)

        layout.addWidget(self._build_about_card())
        layout.addWidget(self._build_update_card())
        layout.addStretch(1)

    def _card(self, title: str) -> tuple[Card, QVBoxLayout]:
        card = Card(radius=10)
        body = QVBoxLayout(card)
        body.setContentsMargins(20, 16, 20, 18)
        body.setSpacing(14)
        body.addWidget(_title_label(title))
        return card, body

    @staticmethod
    def _row(layout: QVBoxLayout, title: str, subtitle: str, control: QWidget) -> None:
        row = QHBoxLayout()
        row.setSpacing(12)
        text = QVBoxLayout()
        text.setSpacing(1)
        text.addWidget(_title_label(title))
        if subtitle:
            text.addWidget(MutedLabel(subtitle, size=11))
        row.addLayout(text, 1)
        control.setMinimumWidth(220)
        row.addWidget(control, 0, Qt.AlignmentFlag.AlignVCenter)
        layout.addLayout(row)

    def _build_about_card(self) -> Card:
        # 卡片标题不叫「关于」：页面标题已经是它了，重复出现只会显得没做完。
        card, body = self._card("版本与来源")

        head = QVBoxLayout()
        head.setSpacing(2)
        self.app_name_label = TextLabel(APP_PROJECT, size=16, bold=True)
        head.addWidget(self.app_name_label)
        self.version_label = MutedLabel(f"版本 {VERSION} · 本地运行的翻译客户端", size=12)
        head.addWidget(self.version_label)
        body.addLayout(head)

        body.addWidget(
            MutedLabel(
                "免费公网接口，无需 API Key；划词、截屏、原地替换、实时字幕都在本机完成，"
                "除了翻译请求本身不会上传任何内容。",
                size=11,
            )
        )

        # 官方分发渠道：软件里必须留一个能核对来源的入口，否则改包伪冒无从辨认。
        official_row = QHBoxLayout()
        official_row.setSpacing(8)
        self.github_button = PrimaryPushButton(FluentIcon.GITHUB, "官方 GitHub 仓库")
        self.github_button.setToolTip(PROJECT_URL)
        self.github_button.clicked.connect(self._open_project_page)
        self.releases_button = PushButton("下载与发行版")
        self.releases_button.clicked.connect(self._open_releases_page)
        self.gitee_button = PushButton("Gitee 镜像")
        self.gitee_button.setToolTip(f"{PROJECT_GITEE_URL}\n国内网络打不开 GitHub 时用这个")
        self.gitee_button.clicked.connect(self._open_gitee_page)
        service_button = HyperlinkButton(SERVICE_HOME, "服务主页")
        official_row.addWidget(self.github_button)
        official_row.addWidget(self.releases_button)
        official_row.addWidget(self.gitee_button)
        official_row.addWidget(service_button)
        official_row.addStretch(1)
        body.addLayout(official_row)

        body.addWidget(
            MutedLabel(
                f"GitHub 为主渠道：{PROJECT_URL}\n"
                f"Gitee 镜像同步：{PROJECT_GITEE_URL}\n"
                "只有这两个地址；遇到同名软件请核对本页地址与版本号，"
                "改包版本常伴随后门或广告注入。",
                size=11,
            )
        )
        body.addWidget(
            MutedLabel(
                f"Gitee 镜像的发行版不含 PDF 双语扩展（单文件超过 Gitee 100 MB 上限），"
                "需要它请用「扩展中心 → 在线目录」安装，或去 GitHub 发行版下载。",
                size=11,
            )
        )

        paths = QHBoxLayout()
        paths.setSpacing(8)
        paths.addWidget(MutedLabel(f"数据目录：{data_dir()}", size=11), 1)
        open_button = PushButton("打开数据目录")
        open_button.setFixedHeight(32)
        open_button.clicked.connect(self._open_data_dir)
        paths.addWidget(open_button, 0, Qt.AlignmentFlag.AlignVCenter)
        body.addLayout(paths)

        reset_button = PushButton("恢复默认设置")
        reset_button.setToolTip("除窗口位置外的全部设置都会回到出厂值")
        reset_button.clicked.connect(self._reset_clicked)
        body.addWidget(reset_button, 0, Qt.AlignmentFlag.AlignLeft)
        return card

    def _build_update_card(self) -> Card:
        card, body = self._card("软件更新")
        body.addWidget(
            MutedLabel(
                "按所选更新源读发行版信息判断新旧：后台下载并校验 SHA-256，"
                "再由临时脚本替换、自动重启。",
                size=11,
            )
        )

        source_row = QHBoxLayout()
        source_row.setSpacing(8)
        source_title = QVBoxLayout()
        source_title.setSpacing(2)
        source_title.addWidget(_title_label(tr("update.source")))
        source_title.addWidget(
            MutedLabel(
                "GitHub 接口对未登录请求限流（每小时 60 次／出口 IP）；"
                "国内网络打不开或提示限流时，换成「仅 Gitee 镜像」。",
                size=11,
            )
        )
        source_row.addLayout(source_title, 1)
        self.update_source_combo = ComboBox()
        self.update_source_combo.setFixedWidth(268)
        for value in SOURCES:
            self.update_source_combo.addItem(tr("update." + value), userData=value)
        self.update_source_combo.currentIndexChanged.connect(self._on_update_source_changed)
        source_row.addWidget(self.update_source_combo, 0, Qt.AlignmentFlag.AlignVCenter)
        body.addLayout(source_row)

        info = QHBoxLayout()
        info.setSpacing(8)
        info.addWidget(_title_label("当前版本"))
        self.update_version_label = MutedLabel(f"{VERSION} (build {BUILD_ID})", size=12)
        info.addWidget(self.update_version_label)
        info.addStretch(1)
        self.update_page_button = PushButton("打开发布页")
        self.update_page_button.setFixedHeight(34)
        self.update_page_button.setToolTip("手动下载：接口限流或镜像不通时也能自己拿包（按当前更新源打开）")
        self.update_page_button.clicked.connect(self._open_source_page)
        info.addWidget(self.update_page_button)
        self.update_check_button = PushButton(tr("update.check"))
        self.update_check_button.setFixedHeight(34)
        self.update_check_button.clicked.connect(self._check_update)
        info.addWidget(self.update_check_button)
        body.addLayout(info)

        auto = QHBoxLayout()
        auto.setSpacing(8)
        title = QVBoxLayout()
        title.setSpacing(2)
        title.addWidget(_title_label("启动时自动检查"))
        title.addWidget(MutedLabel("启动 6 秒后在后台查一次，不打扰使用", size=11))
        auto.addLayout(title)
        auto.addStretch(1)
        self.update_auto_switch = SwitchButton()
        self.update_auto_switch.setToolTip("启动后自动检查一次新版本")
        self.update_auto_switch.setOnText("")
        self.update_auto_switch.setOffText("")
        self.update_auto_switch.checkedChanged.connect(self._on_update_auto_changed)
        auto.addWidget(self.update_auto_switch)
        body.addLayout(auto)

        self.update_state = MutedLabel("", size=11)
        body.addWidget(self.update_state)
        self.update_progress = ProgressBar()
        self.update_progress.setRange(0, 100)
        self.update_progress.setValue(0)
        self.update_progress.setVisible(False)
        body.addWidget(self.update_progress)
        return card

    # ------------------------------------------------------------------- state
    def reload(self) -> None:
        self.version_label.setText(f"版本 {VERSION} · 本地运行的翻译客户端")
        self.update_version_label.setText(f"{VERSION} (build {BUILD_ID})")
        self.update_auto_switch.setChecked(bool(settings.get("update_check_on_start", True)))
        index = self.update_source_combo.findData(self._update_source())
        if index >= 0:
            self.update_source_combo.setCurrentIndex(index)

    def _update_source(self) -> str:
        value = str(settings.get("update_source", "auto") or "auto")
        return value if value in SOURCES else "auto"

    def _on_update_source_changed(self, _index: int) -> None:
        settings.set("update_source", str(self.update_source_combo.currentData() or "auto"))
        settings.save()
        # 换源之后旧结果不可信（不同的接口、不同的缓存），提示重新查一次
        self.update_state.setText(tr("update.switch"))

    def _on_update_auto_changed(self, checked: bool) -> None:
        settings.set("update_check_on_start", bool(checked))
        settings.save()

    def _auto_check_once(self) -> None:
        if self._auto_checked:
            return
        self._auto_checked = True
        self._auto_check_update()

    def _auto_check_update(self) -> None:
        if not bool(settings.get("update_check_on_start", True)):
            return
        if not getattr(sys, "frozen", False):
            return
        # 启动时不强制刷新：15 分钟内查过就直接用缓存，免得每次都去撞 GitHub 的限流
        self._check_update(force=False)

    # ---------------------------------------------------------------- feedback
    def _toast(self, kind, title: str, content: str) -> None:
        """统一的小提示：不抢焦点、几秒后自动消失。"""
        kind(
            title=title,
            content=content,
            duration=4000,
            position=InfoBarPosition.TOP_RIGHT,
            parent=self,
        )

    # ------------------------------------------------------------------ update
    def _check_update(self, force: bool = True) -> None:
        from ..ui.update_worker import UpdateCheckWorker  # 延迟导入：只有点按钮才需要

        if self._update_worker is not None and self._update_worker.isRunning():
            return
        self.update_state.setText("正在检查…")
        self.update_check_button.setEnabled(False)
        worker = UpdateCheckWorker(
            channel=str(settings.get("update_channel", "stable") or "stable"),
            source=self._update_source(),
            force=force,
        )
        worker.checked.connect(self._on_update_checked)
        worker.failed.connect(self._on_update_failed)
        worker.finished.connect(self._on_update_check_finished)
        self._update_worker = worker
        worker.start()

    def _on_update_check_finished(self) -> None:
        worker = self._update_worker
        self._update_worker = None
        if worker is not None:
            worker.deleteLater()
        self.update_check_button.setEnabled(True)

    def _on_update_checked(self, status) -> None:
        message = status.message
        source = str(getattr(status, "source", "") or "")
        if source:
            message = f"{message}（来源：{_source_label(source)}）"
        self.update_state.setText(message)
        self._last_status = status
        if not status.ok:
            self._toast(InfoBar.error, tr("update.checkFailed"), message)
            return
        release = getattr(status, "release", None)
        if status.available and release is not None:
            self.update_state.setToolTip(str(getattr(release, "notes", ""))[:800])
            self._toast(InfoBar.success, "发现新版本", message)
            self._offer_update(release)
            return
        self._toast(InfoBar.success, "已是最新", message)

    def _on_update_failed(self, message: str) -> None:
        self.update_state.setText(message + "（可点「打开发布页」手动下载）")
        self._toast(InfoBar.error, tr("update.checkFailed"), message)

    def _offer_update(self, release) -> None:
        """发现新版本 → 问一次，愿意就后台下载。"""
        from qfluentwidgets import MessageBox

        from ..ui.update_worker import install_kind, pick_asset

        kind = install_kind()
        asset = pick_asset(release, kind)
        title = "发现新版本 " + release.display_version
        if release.version == VERSION:
            title = self._last_status.message
        if kind == "source":
            box = MessageBox(
                title,
                "{0}\n\n源码运行模式不能自我替换，请到发布页下载新版。".format(
                    str(getattr(release, "notes", "") or "")[:600]
                ),
                self,
            )
            box.yesButton.setText("去发布页")
            box.cancelButton.setText("知道了")
            if box.exec():
                self._open_releases_page()
            return
        if asset is None:
            self._toast(InfoBar.warning, tr("update.package"), tr("update.noPackage"))
            return

        size = asset.size / 1048576 if getattr(asset, "size", 0) else 0
        box = MessageBox(
            title,
            "{0}\n\n当前版本 {1} → 新版本 {2}\n下载 {3}（{4:.1f} MB），"
            "下载完成后会询问是否立即重启安装。".format(
                str(getattr(release, "notes", "") or "")[:600],
                VERSION,
                release.display_version,
                asset.name,
                size,
            ),
            self,
        )
        box.yesButton.setText("立即下载并更新")
        box.cancelButton.setText("稍后")
        if not box.exec():
            return
        self._start_update_download(release, asset)

    def _start_update_download(self, release, asset) -> None:
        from ..ui.update_worker import UpdateDownloadWorker

        if self._download_worker is not None and self._download_worker.isRunning():
            return
        self.update_progress.setVisible(True)
        self.update_progress.setValue(0)
        self.update_check_button.setEnabled(False)
        self.update_state.setText("正在下载 {0}…".format(asset.name))
        worker = UpdateDownloadWorker(release, asset=asset)
        worker.progressed.connect(self._on_update_progress)
        worker.ready.connect(self._on_update_ready)
        worker.failed.connect(self._on_update_download_failed)
        worker.finished.connect(self._on_update_download_finished)
        self._download_worker = worker
        worker.start()

    def _on_update_progress(self, done: int, total: int) -> None:
        if total > 0:
            self.update_progress.setValue(int(done * 100 / total))
            self.update_state.setText(
                "正在下载… {0:.1f} / {1:.1f} MB".format(done / 1048576, total / 1048576)
            )
        else:
            self.update_state.setText("正在下载… {0:.1f} MB".format(done / 1048576))

    def _on_update_download_finished(self) -> None:
        worker = self._download_worker
        self._download_worker = None
        if worker is not None:
            worker.deleteLater()
        self.update_check_button.setEnabled(True)

    def _on_update_download_failed(self, message: str) -> None:
        self.update_progress.setVisible(False)
        self.update_state.setText(message)
        self._toast(InfoBar.error, tr("update.downloadFailed"), message)

    def _on_update_ready(self, path, release) -> None:
        from qfluentwidgets import MessageBox

        self.update_progress.setValue(100)
        self.update_state.setText("更新包已就绪：{0}".format(Path(path).name))
        box = MessageBox(
            "更新已下载",
            "{0} 已下载并校验通过。\n\n立即重启完成安装？"
            "（会关闭当前窗口，替换文件后自动重新打开）".format(release.version),
            self,
        )
        box.yesButton.setText("立即重启安装")
        box.cancelButton.setText("稍后")
        if box.exec():
            self._apply_update(path)
        else:
            self._toast(
                InfoBar.info,
                "稍后安装",
                "更新包已保存，下次可以再点「检查更新」安装。",
            )

    def _apply_update(self, path) -> None:
        from PyQt6.QtWidgets import QApplication

        from ..core.updater import Updater
        from ..ui.update_worker import build_apply_script, install_kind

        # 源码运行时 sys.executable 是 python.exe，真按下去会把解释器目录当程序目录替换。
        if install_kind() == "source":
            self.update_state.setText("源码模式不自动替换：请从发布页下载新版，或直接 git pull。")
            self._toast(
                InfoBar.warning,
                "源码模式不自动替换",
                "请到发布页下载新版，或直接 git pull。",
            )
            return

        try:
            script = build_apply_script(Path(path))
            Updater.launch_script(script)
        except Exception as exc:  # noqa: BLE001
            self._toast(InfoBar.error, tr("update.script"), str(exc))
            return

        # 先把托盘、代理、扩展收掉，再退出；批处理会等本进程消失才开始覆盖。
        window = self.window()
        shutdown = getattr(window, "_shutdown", None)
        if callable(shutdown):
            try:
                shutdown()
            except Exception:  # noqa: BLE001
                pass
        QApplication.instance().quit()

    # ------------------------------------------------------------------ links
    def _open_project_page(self) -> None:
        self._open_url(PROJECT_URL, "无法打开浏览器")

    def _open_releases_page(self) -> None:
        self._open_url(PROJECT_RELEASES_URL, "无法打开浏览器")

    def _open_gitee_page(self) -> None:
        self._open_url(PROJECT_GITEE_URL, "无法打开浏览器")

    def _open_source_page(self) -> None:
        """「打开发布页」跟着更新源走：只选 Gitee 的人不该被送到 GitHub。"""
        if self._update_source() == "gitee":
            self._open_url(PROJECT_GITEE_RELEASES_URL, "无法打开浏览器")
            return
        self._open_releases_page()

    def _open_url(self, url: str, error_title: str) -> None:
        from PyQt6.QtGui import QDesktopServices

        if not QDesktopServices.openUrl(QUrl(url)):
            InfoBar.error(
                title=error_title,
                content=f"请手动访问：{url}",
                duration=5000,
                position=InfoBarPosition.TOP_RIGHT,
                parent=self,
            )

    def _open_data_dir(self) -> None:
        path = Path(data_dir())
        try:
            os.startfile(str(path))  # type: ignore[attr-defined]
        except Exception as exc:  # noqa: BLE001
            InfoBar.error(
                title="无法打开目录",
                content=f"{path}（{exc}）",
                duration=4000,
                position=InfoBarPosition.TOP_RIGHT,
                parent=self,
            )

    def _reset_clicked(self) -> None:
        self.resetRequested.emit()

    # ---------------------------------------------------------------- cleanup
    def shutdown(self) -> None:
        """退出前收掉检查/下载线程，别让 QThread 带着窗口一起被销毁。"""
        for attr in ("_update_worker", "_download_worker"):
            worker = getattr(self, attr, None)
            if worker is None:
                continue
            try:
                cancel = getattr(worker, "cancel", None)
                if callable(cancel):
                    cancel()
                if worker.isRunning():
                    worker.wait(4000)
            except Exception:  # noqa: BLE001 - 退出路径不该再抛
                pass
            setattr(self, attr, None)
