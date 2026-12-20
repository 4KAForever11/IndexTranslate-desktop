"""自动更新：查发行版（GitHub / Gitee）、下载校验、生成「退出后替换」的批处理。

为什么不自己覆盖文件：Windows 上正在运行的 exe 是被锁定的，任何进程都无法替换它。
所以这里只**生成一个等待脚本**，等主程序退出后由 cmd 完成解压、替换、重启。
脚本用系统代码页（中文系统是 936）写盘，中文安装路径才不会在 cmd 里乱码。
"""
from __future__ import annotations

from .i18n import t as tr

import hashlib
import json
import os
import re
import subprocess
import tempfile
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable

import httpx

from .api_client import new_client
from .config import APP_PROJECT, BUILD_ID, VERSION, data_dir

GITHUB_API = "https://api.github.com"
DEFAULT_REPO = "4KAForever11/IndexTranslate-desktop"
GITEE_API = "https://gitee.com/api/v5"
GITEE_REPO = "Oceanforever11/IndexTranslate-desktop"
USER_AGENT = "IndexTranslate-Updater/1.0"
CHECK_TIMEOUT = 25.0

# 更新源：auto = GitHub 优先、失败退 Gitee；github / gitee = 只用那一个。
# 有人能连 GitHub 不能连 Gitee，也有人正好相反，所以让用户自己选一个靠得住的。
GITHUB_ACCELERATOR = "https://gh-proxy.gdpicp.top/"
SOURCES = ("auto", "github_proxy", "github", "gitee")
SOURCE_LABELS = {
    "auto": "自动（GitHub 优先，失败退 Gitee）",
    "github_proxy": "GitHub 国内加速",
    "github": "GitHub 直连",
    "gitee": "仅 Gitee 镜像",
}

# GitHub 对未认证请求按出口 IP 限流（每小时 60 次），国内运营商/校园网出口常被上百人共用，
# 403 是常态。所以除了官方 API，还准备了一份由 tools/make_latest_json.py 生成的静态清单，
# 放在仓库里（jsDelivr 有 CDN 缓存、raw 兜底），限流时自动改读它。
MANIFEST_TEMPLATES = (
    "https://cdn.jsdelivr.net/gh/{repo}@main/updates/latest.json",
    "https://raw.githubusercontent.com/{repo}/main/updates/latest.json",
)
# Gitee 侧的等效清单：Gitee 发行版附件不带 SHA-256，这份清单补上了校验值。
GITEE_MANIFEST_TEMPLATES = (
    "https://gitee.com/{repo}/raw/main/updates/latest-gitee.json",
    "https://gitee.com/{repo}/raw/main/updates/latest.json",
)
CACHE_TTL = 900.0   # 15 分钟内复用上次结果，避免每次启动都去撞限流

_VERSION_RE = re.compile(r"^v?(\d+)\.(\d+)\.(\d+)")


class UpdateError(RuntimeError):
    """更新失败：消息直接给用户看。"""


def version_key(text: str) -> tuple[int, int, int]:
    match = _VERSION_RE.match((text or "").strip())
    if not match:
        return (0, 0, 0)
    return tuple(int(part) for part in match.groups())  # type: ignore[return-value]


def is_newer(candidate: str, current: str = VERSION) -> bool:
    return version_key(candidate) > version_key(current)


@dataclass
class Asset:
    name: str
    url: str
    size: int = 0
    digest: str = ""

    @property
    def is_zip(self) -> bool:
        return self.name.lower().endswith(".zip")

    @property
    def is_exe(self) -> bool:
        return self.name.lower().endswith(".exe")


def _build_id(data: dict[str, Any]) -> int:
    value = str(data.get("build_id", ""))
    return int(value) if re.fullmatch(r"[0-9]{1,18}", value) else 0


@dataclass
class ReleaseInfo:
    tag: str
    version: str
    name: str
    notes: str
    page_url: str
    published_at: str = ""
    prerelease: bool = False
    assets: list[Asset] = field(default_factory=list)
    build_id: int = 0

    @property
    def display_version(self) -> str:
        return f"{self.version} (build {self.build_id})" if self.build_id else self.version

    @classmethod
    def from_json(cls, data: dict[str, Any]) -> "ReleaseInfo":
        tag = str(data.get("tag_name") or "")
        assets = []
        for item in data.get("assets") or []:
            try:
                assets.append(
                    Asset(
                        name=str(item.get("name") or ""),
                        url=str(item.get("browser_download_url") or ""),
                        size=int(item.get("size") or 0),
                        digest=str(item.get("digest") or ""),
                    )
                )
            except (TypeError, ValueError):
                continue
        return cls(
            tag=tag,
            version=tag.lstrip("v") or "0.0.0",
            name=str(data.get("name") or tag),
            notes=str(data.get("body") or ""),
            page_url=str(data.get("html_url") or ""),
            # Gitee 的发行版接口给的是 created_at，没有 published_at
            published_at=str(data.get("published_at") or data.get("created_at") or ""),
            build_id=_build_id(data),
            prerelease=bool(data.get("prerelease")),
            assets=assets,
        )

    @classmethod
    def from_manifest(cls, data: dict[str, Any]) -> "ReleaseInfo":
        """解析仓库里的静态清单（updates/latest.json），字段与 ReleaseInfo 对齐。"""
        tag = str(data.get("tag") or data.get("version") or "")
        if tag and not tag.startswith("v"):
            tag = f"v{tag}"
        assets = []
        for item in data.get("assets") or []:
            if not isinstance(item, dict):
                continue
            name = str(item.get("name") or "")
            url = str(item.get("url") or "")
            if not name or not url:
                continue
            assets.append(
                Asset(
                    name=name,
                    url=url,
                    size=int(item.get("size") or 0),
                    digest=str(item.get("sha256") or item.get("digest") or ""),
                )
            )
        return cls(
            tag=tag,
            version=tag.lstrip("v") or "0.0.0",
            name=str(data.get("name") or tag),
            notes=str(data.get("notes") or data.get("body") or ""),
            page_url=str(data.get("page_url") or data.get("html_url") or ""),
            published_at=str(data.get("published_at") or ""),
            build_id=_build_id(data),
            prerelease=bool(data.get("prerelease")),
            assets=assets,
        )

    # ------------------------------------------------------------------ 选择
    def folder_asset(self) -> Asset | None:
        for asset in self.assets:
            if asset.is_zip and "win64" in asset.name.lower():
                return asset
        for asset in self.assets:
            if asset.is_zip and not asset.name.lower().startswith("ext-"):
                return asset
        return None

    def onefile_asset(self) -> Asset | None:
        for asset in self.assets:
            lowered = asset.name.lower()
            if asset.is_exe and "onefile" in lowered:
                return asset
        for asset in self.assets:
            if asset.is_exe:
                return asset
        return None


@dataclass
class UpdateStatus:
    ok: bool
    message: str
    release: ReleaseInfo | None = None
    available: bool = False
    checked_at: float = 0.0
    source: str = ""        # github-api / github-manifest / gitee-api / gitee-manifest

    def as_dict(self) -> dict[str, Any]:
        return {
            "ok": self.ok,
            "message": self.message,
            "available": self.available,
            "version": self.release.version if self.release else "",
            "build_id": self.release.build_id if self.release else 0,
            "checked_at": self.checked_at,
            "source": self.source,
        }


class Updater:
    """按选定更新源查最新版 → 下载资产 → 生成替换脚本。"""

    def __init__(
        self,
        *,
        repo: str = DEFAULT_REPO,
        current_version: str = VERSION,
        current_build_id: int = BUILD_ID,
        channel: str = "stable",
        timeout: float = CHECK_TIMEOUT,
        api_base: str = GITHUB_API,
        manifest_urls: tuple[str, ...] | None = None,
        source: str = "auto",
        gitee_repo: str = GITEE_REPO,
        gitee_api_base: str = GITEE_API,
        gitee_manifest_urls: tuple[str, ...] | None = None,
    ) -> None:
        self.repo = repo
        self.current_version = current_version
        self.current_build_id = current_build_id
        self.channel = channel or "stable"
        self.timeout = timeout
        self.api_base = api_base.rstrip("/")
        self.manifest_urls = (
            manifest_urls
            if manifest_urls is not None
            else tuple(template.format(repo=repo) for template in MANIFEST_TEMPLATES)
        )
        self.source = source if source in SOURCES else "auto"
        self.gitee_repo = gitee_repo
        self.gitee_api_base = gitee_api_base.rstrip("/")
        self.gitee_manifest_urls = (
            gitee_manifest_urls
            if gitee_manifest_urls is not None
            else tuple(template.format(repo=gitee_repo) for template in GITEE_MANIFEST_TEMPLATES)
        )

    # ------------------------------------------------------------------ 查询
    def _headers(self) -> dict[str, str]:
        return {
            "Accept": "application/vnd.github+json",
            "User-Agent": USER_AGENT,
        }

    @staticmethod
    def _gitee_headers() -> dict[str, str]:
        return {
            "Accept": "application/json",
            "User-Agent": USER_AGENT,
        }

    @staticmethod
    def _rate_limit_message() -> str:
        return tr("update.limit")

    def _get(self, path: str, *, base: str | None = None, headers: dict[str, str] | None = None) -> Any:
        url = f"{base or self.api_base}{path}"
        try:
            with new_client(self.timeout) as client:
                response = client.get(url, headers=headers or self._headers())
        except httpx.HTTPError as exc:
            raise UpdateError(tr("update.connect", exc=exc)) from exc
        if response.status_code == 404:
            return None
        if response.status_code in (403, 429):
            raise UpdateError(self._rate_limit_message())
        if response.status_code >= 400:
            raise UpdateError(tr("update.http", status=response.status_code))
        try:
            return response.json()
        except json.JSONDecodeError as exc:
            raise UpdateError(tr("update.invalid")) from exc

    # ------------------------------------------------------------------ 镜像清单
    def _get_manifest(self, url: str) -> dict[str, Any]:
        try:
            with new_client(self.timeout) as client:
                response = client.get(url, headers={"User-Agent": USER_AGENT})
        except httpx.HTTPError as exc:
            raise UpdateError(tr("update.mirror", exc=exc)) from exc
        if response.status_code >= 400:
            raise UpdateError(tr("update.mirrorHttp", status=response.status_code))
        try:
            data = response.json()
        except json.JSONDecodeError as exc:
            raise UpdateError(tr("update.json")) from exc
        if not isinstance(data, dict) or not (data.get("tag") or data.get("version")):
            raise UpdateError(tr("update.noVersion"))
        return data

    def manifest(self) -> ReleaseInfo | None:
        """限流/断网时的兜底：仓库里的静态更新清单。"""
        errors: list[str] = []
        for url in self.manifest_urls:
            try:
                return ReleaseInfo.from_manifest(self._get_manifest(url))
            except UpdateError as exc:
                errors.append(f"{url.split('/')[2]}：{exc}")
        if errors:
            raise UpdateError("；".join(errors))
        return None

    # ------------------------------------------------------------------ Gitee
    def latest_gitee(self) -> ReleaseInfo | None:
        """Gitee 发行版接口（公开仓库无需 token）。"""
        data = self._get(
            f"/repos/{self.gitee_repo}/releases/latest",
            base=self.gitee_api_base,
            headers=self._gitee_headers(),
        )
        if not isinstance(data, dict):
            return None
        return ReleaseInfo.from_json(data)

    def manifest_gitee(self) -> ReleaseInfo | None:
        """Gitee 仓库里的静态清单：发行版附件不带 SHA-256，校验值从这里补。"""
        errors: list[str] = []
        for url in self.gitee_manifest_urls:
            try:
                return ReleaseInfo.from_manifest(self._get_manifest(url))
            except UpdateError as exc:
                errors.append(f"{url.split('/')[2]}：{exc}")
        if errors:
            raise UpdateError("；".join(errors))
        return None

    def _enrich_assets(self, release: ReleaseInfo, *, github: bool = False) -> ReleaseInfo:
        """用仓库清单补齐 Gitee 发行版缺失的信息（失败就算了，不阻塞检查）。

        Gitee 的附件对象只有名字和下载地址：既没有 `sha256`，也没有 `size`。
        缺校验值就没法验证下载完整性，缺体积界面上会显示「0.0 MB」，
        所以这两样都从 `latest-gitee.json` 里补。
        """
        need_digest = any(not asset.digest for asset in release.assets)
        need_size = any(not asset.size for asset in release.assets)
        same = release.version == self.current_version
        if not same and (github or not (need_digest or need_size)):
            return release
        try:
            manifest = self.manifest() if github else self.manifest_gitee()
        except (UpdateError, TypeError, ValueError):
            return release
        if manifest is None or manifest.version != release.version:
            return release
        minimum_build = max(release.build_id, self.current_build_id) if same else release.build_id
        if manifest.build_id > minimum_build:
            # Keep the new build's asset URLs and checksums together.
            if manifest.assets:
                return manifest
            release.build_id = manifest.build_id
            return release
        if release.build_id != manifest.build_id:
            return release
        known = {asset.name: asset for asset in manifest.assets}
        for asset in release.assets:
            source = known.get(asset.name)
            if source is None:
                continue
            if not asset.digest and source.digest:
                asset.digest = source.digest
            if not asset.size and source.size:
                asset.size = source.size
        return release

    def _attempts(self) -> list[tuple[str, str, Callable[[], "ReleaseInfo | None"]]]:
        """按当前更新源排出尝试顺序：(来源标记, 提示语, 取数函数)。"""
        if self.source in ("github", "github_proxy"):
            return [
                ("github-api", "", self.latest),
                ("github-manifest", tr("update.ghFallback"), self.manifest),
            ]
        if self.source == "gitee":
            return [
                ("gitee-api", "", self.latest_gitee),
                ("gitee-manifest", tr("update.gtFallback"), self.manifest_gitee),
            ]
        return [
            ("github-api", "", self.latest),
            ("github-manifest", tr("update.ghFallback"), self.manifest),
            ("gitee-api", tr("update.mirrorFallback"), self.latest_gitee),
            ("gitee-manifest", tr("update.manifestFallback"), self.manifest_gitee),
        ]

    # ------------------------------------------------------------------ 缓存
    def _cache_path(self) -> Path:
        return Path(data_dir()) / "update_cache.json"

    def _read_cache(self, *, max_age: float = CACHE_TTL) -> dict[str, Any] | None:
        try:
            data = json.loads(self._cache_path().read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            return None
        if not isinstance(data, dict):
            return None
        if data.get("current") != self.current_version:
            return None
        if data.get("current_build_id", 0) != self.current_build_id:
            return None
        if (data.get("source") or "auto") != self.source:
            return None      # 换了更新源就别复用上一来源的结果
        try:
            age = time.time() - float(data.get("checked_at") or 0)
        except (TypeError, ValueError):
            return None
        if age < 0 or age > max_age:
            return None
        release = data.get("release")
        return release if isinstance(release, dict) else None

    def _write_cache(self, release: ReleaseInfo, source: str = "") -> None:
        payload = {
            "current": self.current_version,
            "current_build_id": self.current_build_id,
            "source": self.source,
            "checked_at": time.time(),
            "release": {
                "tag": release.tag,
                "version": release.version,
                "build_id": release.build_id,
                "name": release.name,
                "notes": release.notes,
                "page_url": release.page_url,
                "published_at": release.published_at,
                "prerelease": release.prerelease,
                "_source": source,
                "assets": [
                    {"name": asset.name, "url": asset.url, "size": asset.size, "sha256": asset.digest}
                    for asset in release.assets
                ],
            },
        }
        try:
            path = self._cache_path()
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8")
        except OSError:
            pass

    def latest(self) -> ReleaseInfo | None:
        if self.channel == "beta":
            data = self._get(f"/repos/{self.repo}/releases?per_page=10")
            if not data:
                return None
            for item in data:
                if isinstance(item, dict):
                    release = ReleaseInfo.from_json(item)
                    if is_newer(release.version, self.current_version):
                        return release
            if isinstance(data, list) and data:
                return ReleaseInfo.from_json(data[0])
            return None
        data = self._get(f"/repos/{self.repo}/releases/latest")
        if not isinstance(data, dict):
            return None
        return ReleaseInfo.from_json(data)

    def _status(self, release: ReleaseInfo | None, note: str = "", source: str = "") -> UpdateStatus:
        checked_at = round(time.time(), 3)
        if release is None:
            return UpdateStatus(ok=True, message="还没有发布任何版本。", checked_at=checked_at, source=source)
        hotfix = release.version == self.current_version and release.build_id > self.current_build_id
        available = is_newer(release.version, self.current_version) or hotfix
        if not available:
            return UpdateStatus(
                ok=True,
                message=f"已是最新版本 {self.current_version}。{note}",
                release=release,
                checked_at=checked_at,
                source=source,
            )
        return UpdateStatus(
            ok=True,
            message=(tr("update.hotfix", version=release.version, old=self.current_build_id,
                        new=release.build_id) if hotfix else
                     f"发现新版本 {release.version}（当前 {self.current_version}）。") + note,
            release=release,
            available=True,
            checked_at=checked_at,
            source=source,
        )

    def check(self, *, force: bool = False, use_cache: bool = True) -> UpdateStatus:
        """查最新版本。

        顺序：本地缓存（15 分钟内）→ 按「更新源」依次尝试（见 ``_attempts``）。
        auto 是 GitHub API → GitHub 静态清单 → Gitee 接口 → Gitee 清单；
        选了「仅 Gitee」就完全不碰 GitHub，国内网络下反而更稳。
        ``force=True`` 跳过缓存，用于用户手动点「检查更新」。
        """
        if use_cache and not force:
            cached = self._read_cache()
            if cached is not None:
                return self._status(
                    ReleaseInfo.from_manifest(cached),
                    note="（15 分钟内已检查过）",
                    source=str(cached.get("_source") or ""),
                )

        errors: list[str] = []
        for key, note, fetch in self._attempts():
            try:
                release = fetch()
            except UpdateError as exc:
                errors.append(f"{key}：{exc}")
                continue
            if release is None:
                errors.append(tr("update.noResult", provider=key))
                continue
            if key == "github-api" and release.version == self.current_version:
                release = self._enrich_assets(release, github=True)
            elif key == "gitee-api":
                release = self._enrich_assets(release)
            self._write_cache(release, source=key)
            return self._status(release, note, source=key)

        raise UpdateError(" · ".join(errors) or tr("update.checkFailed"))

    # ------------------------------------------------------------------ 下载
    def download(
        self,
        asset: Asset,
        dest_dir: Path | str,
        *,
        progress: Callable[[int, int], None] | None = None,
        cancel=None,
    ) -> Path:
        if not asset.name or Path(asset.name).name != asset.name or asset.name in (".", ".."):
            raise UpdateError(tr("update.noPackage"))
        urls = [asset.url]
        expected = asset.digest.lower().removeprefix("sha256:")
        # Only relay public release assets with an independently obtained digest.
        if (self.source in ("auto", "github_proxy")
                and re.fullmatch(r"[0-9a-f]{64}", expected)
                and asset.url.startswith(f"https://github.com/{self.repo}/releases/download/")):
            urls.insert(0, GITHUB_ACCELERATOR + asset.url)
        for url in urls:
            if cancel is not None and cancel.is_set():
                raise UpdateError(tr("update.cancelled"))
            try:
                return self._download_from(url, asset, Path(dest_dir), progress, cancel, expected)
            except UpdateError:
                if url == asset.url or (cancel is not None and cancel.is_set()):
                    raise
        raise UpdateError(tr("update.noPackage"))

    def _download_from(self, url, asset, dest_dir, progress, cancel, expected) -> Path:
        dest_dir.mkdir(parents=True, exist_ok=True)
        target = dest_dir / asset.name
        part = target.with_suffix(target.suffix + ".part")
        digest = hashlib.sha256()
        done = 0
        try:
            with new_client(max(60.0, self.timeout)) as client:
                with client.stream("GET", url, headers={"User-Agent": USER_AGENT}) as response:
                    if response.status_code != 200:
                        raise UpdateError(tr("update.downloadHttp", status=response.status_code))
                    total = asset.size or int(response.headers.get("content-length") or 0)
                    with part.open("wb") as handle:
                        for chunk in response.iter_bytes(65536):
                            if cancel is not None and cancel.is_set():
                                raise UpdateError(tr("update.cancelled"))
                            handle.write(chunk)
                            digest.update(chunk)
                            done += len(chunk)
                            if progress is not None:
                                progress(done, total)
            if (asset.size and done != asset.size) or (expected and expected != digest.hexdigest()):
                raise UpdateError(tr("update.checksum"))
            os.replace(part, target)
            return target
        except (httpx.HTTPError, ValueError) as exc:
            raise UpdateError(tr("update.error", exc=exc)) from exc
        finally:
            part.unlink(missing_ok=True)

    # ------------------------------------------------------------------ 应用
    def write_update_script(
        self,
        downloaded: Path,
        *,
        app_dir: Path | str,
        exe_name: str,
        expected_version: str = "",
        pid: int | None = None,
        script_dir: Path | str | None = None,
    ) -> Path:
        """生成「等进程退出 → 解压替换 → 重启」的 PowerShell 脚本。

        为什么不用 .bat：批处理是**按控制台代码页**解释字节的。中文用户名/中文安装路径
        在 chcp 65001 的控制台里（PowerShell 7、Windows Terminal 默认就这样）会被读成
        乱码，于是 Expand-Archive 找不到路径、替换失败。.ps1 用 UTF-8 BOM 写盘，
        路径里是什么字符都不影响；顺带也没有了「cmd 边读边执行、删自己就找不到批处理」
        那一类毛病（2.5.0 用户看到的黑框报错就是它）。
        """
        downloaded = Path(downloaded)
        app_dir = Path(app_dir)
        pid = int(pid or os.getpid())
        script_dir = Path(script_dir) if script_dir else downloaded.parent
        script_dir.mkdir(parents=True, exist_ok=True)
        from uuid import uuid4

        script = script_dir / f"apply-{uuid4().hex}.ps1"
        if downloaded.suffix.lower() not in (".zip", ".exe") or Path(exe_name).name != exe_name:
            raise UpdateError(tr("update.noPackage"))
        # Fail before closing the app on a read-only installation.
        if app_dir.is_dir():
            with tempfile.NamedTemporaryFile(dir=app_dir):
                pass
        values = {
            "package": str(downloaded.resolve()),
            "appDir": str(app_dir.resolve()),
            "exeName": exe_name,
            "expectedVersion": expected_version,
        }
        header = "".join("$"+key+" = '"+value.replace("'", "''")+"'\n" for key, value in values.items())
        script.write_text(header + f"$waitPid = {pid}\n" + _INSTALL, encoding="utf-8-sig")
        return script

    @staticmethod
    def launch_script(script: Path) -> None:
        """Wait until the helper is running before allowing the host to exit."""
        script = script.resolve()
        ready = script.with_suffix(".ready")
        log = script.parent / "IndexTranslate-update.log"
        env = os.environ.copy()
        # Windows PowerShell 5.1 cannot load PowerShell 7's archive/utility modules.
        env.pop("PSMODULEPATH", None)
        # A new onefile bootloader must not reuse the exiting process's _MEI directory.
        for key in list(env):
            if key.startswith("_PYI_") or key == "_MEIPASS2":
                del env[key]
        env["PYINSTALLER_RESET_ENVIRONMENT"] = "1"
        powershell = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
        with log.open("ab") as output:
            proc = subprocess.Popen(
                [str(powershell), "-NoProfile", "-NonInteractive", "-ExecutionPolicy",
                 "Bypass", "-WindowStyle", "Hidden", "-File", str(script)],
                cwd=str(script.parent), env=env, stdin=subprocess.DEVNULL,
                stdout=output, stderr=subprocess.STDOUT, close_fds=True,
                creationflags=subprocess.CREATE_NO_WINDOW,
            )
        deadline = time.monotonic() + 8
        while proc.poll() is None:
            if ready.exists():
                ready.unlink(missing_ok=True)
                return
            if time.monotonic() > deadline:
                proc.terminate()
                proc.wait(timeout=5)
                break
            time.sleep(0.05)
        raise UpdateError(f"{tr('update.script')} ({proc.returncode})\n{log}")


# Keep the helper independent of the installation, including the DLLs it replaces.
_INSTALL = r"""
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$ready = [IO.Path]::ChangeExtension($PSCommandPath, '.ready')
$exe = Join-Path $appDir $exeName
$internal = Join-Path $appDir '_internal'
$work = Join-Path $appDir ('.update-' + [guid]::NewGuid().ToString('N'))
$backup = Join-Path $work 'previous.exe'
$oldLib = Join-Path $work 'previous-internal'
$folder = [IO.Path]::GetExtension($package) -eq '.zip'
$committed = $false
$keepBackup = $false
function Write-Log([string]$message) {
    [Console]::WriteLine(('{0:u} {1}' -f (Get-Date), $message))
}
function Get-ExeDigest([string]$path) {
    $sha = [Security.Cryptography.SHA256]::Create()
    $stream = [IO.File]::OpenRead($path)
    try { [BitConverter]::ToString($sha.ComputeHash($stream)) }
    finally { $stream.Dispose(); $sha.Dispose() }
}
function Invoke-WithRetry([scriptblock]$action) {
    for ($i = 0; $i -lt 40; $i++) {
        try { & $action; return } catch { Start-Sleep -Milliseconds 300 }
    }
    & $action
}
try {
    if (!(Test-Path -LiteralPath $package -PathType Leaf)) { throw 'Package missing' }
    [IO.Directory]::CreateDirectory($work) | Out-Null
    Write-Log "Waiting for $waitPid to exit"
    [IO.File]::WriteAllText($ready, 'ready')
    $deadline = [DateTime]::UtcNow.AddSeconds(90)
    while (Get-Process -Id $waitPid -ErrorAction SilentlyContinue) {
        if ([DateTime]::UtcNow -gt $deadline) { throw 'Application did not exit' }
        Start-Sleep -Milliseconds 250
    }
    $newExe = Join-Path $work 'new.exe'
    if ($folder) {
        $unpack = Join-Path $work 'unpack'
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::ExtractToDirectory($package, $unpack)
        $src = Join-Path $unpack 'IndexTranslate-desktop'
        if (!(Test-Path -LiteralPath $src)) { $src = $unpack }
        $newExe = Join-Path $src 'IndexTranslate-desktop.exe'
        $newLib = Join-Path $src '_internal'
        if (!(Test-Path -LiteralPath $newLib -PathType Container)) { throw 'Incomplete folder package' }
    } else {
        [IO.File]::Copy($package, $newExe)
    }
    $version = [Diagnostics.FileVersionInfo]::GetVersionInfo($newExe).ProductVersion
    if ($expectedVersion -and $version -ne $expectedVersion) { throw "Unexpected version $version" }
    $hash = Get-ExeDigest $newExe
    Invoke-WithRetry { [IO.File]::Move($exe, $backup) }
    if ($folder) {
        Invoke-WithRetry { [IO.Directory]::Move($internal, $oldLib) }
        [IO.Directory]::Move($newLib, $internal)
    }
    [IO.File]::Move($newExe, $exe)
    if ((Get-ExeDigest $exe) -ne $hash) { throw 'Installed EXE mismatch' }
    Write-Log "Installed $version"
    $start = [Diagnostics.ProcessStartInfo]::new($exe)
    $start.WorkingDirectory = $appDir
    $start.UseShellExecute = $false
    $start.WindowStyle = 'Normal'
    $child = [Diagnostics.Process]::Start($start)
    if ($child.WaitForExit(3500)) { throw "Restart exited early ($($child.ExitCode))" }
    $committed = $true
    Write-Log "Relaunched $version PID $($child.Id)"
    Remove-Item -LiteralPath $package -Force -ErrorAction SilentlyContinue
} catch {
    $reason = $_.Exception.Message
    Write-Log "FAILED: $reason"
    try {
        if ([IO.Directory]::Exists($oldLib)) {
            if ([IO.Directory]::Exists($internal)) { [IO.Directory]::Move($internal, $newLib) }
            [IO.Directory]::Move($oldLib, $internal)
        }
        if ([IO.File]::Exists($backup)) {
            if ([IO.File]::Exists($exe)) { [IO.File]::Move($exe, $newExe) }
            [IO.File]::Move($backup, $exe)
        }
    } catch {
        $keepBackup = $true
        $reason += " / Rollback failed: $($_.Exception.Message) ($work)"
        Write-Log $reason
    }
    if (!(Test-Path -LiteralPath $ready)) {
        Add-Type -AssemblyName System.Windows.Forms
        [System.Windows.Forms.MessageBox]::Show("更新未完成，请手动安装。$reason " + [Environment]::NewLine + $package, 'IndexTranslate') | Out-Null
    }
} finally {
    if (!$keepBackup -and [IO.Directory]::Exists($work)) {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
    Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue
}
if (!$committed) { exit 1 }
"""
