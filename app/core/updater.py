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
SOURCES = ("auto", "github", "gitee")
SOURCE_LABELS = {
    "auto": "自动（GitHub 优先，失败退 Gitee）",
    "github": "仅 GitHub",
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
            if asset.is_zip:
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
        if self.source == "github":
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
        dest_dir = Path(dest_dir)
        dest_dir.mkdir(parents=True, exist_ok=True)
        target = dest_dir / asset.name
        part = target.with_suffix(target.suffix + ".part")
        digest = hashlib.sha256()
        done = 0
        try:
            with new_client(max(60.0, self.timeout)) as client:
                with client.stream("GET", asset.url, headers=self._headers()) as response:
                    if response.status_code >= 400:
                        raise UpdateError(tr("update.downloadHttp", status=response.status_code))
                    total = int(response.headers.get("content-length") or asset.size or 0)
                    with part.open("wb") as handle:
                        for chunk in response.iter_bytes(65536):
                            if cancel is not None and cancel.is_set():
                                raise UpdateError(tr("update.cancelled"))
                            handle.write(chunk)
                            digest.update(chunk)
                            done += len(chunk)
                            if progress is not None:
                                progress(done, total)
        except httpx.HTTPError as exc:
            part.unlink(missing_ok=True)
            raise UpdateError(tr("update.error", exc=exc)) from exc
        except UpdateError:
            part.unlink(missing_ok=True)
            raise
        os.replace(part, target)
        expected = (asset.digest or "").lower().removeprefix("sha256:")
        if expected and expected != digest.hexdigest():
            target.unlink(missing_ok=True)
            raise UpdateError(tr("update.checksum"))
        return target

    # ------------------------------------------------------------------ 应用
    def write_update_script(
        self,
        downloaded: Path,
        *,
        app_dir: Path | str,
        exe_name: str,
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
        script = script_dir / "apply-update.ps1"

        if downloaded.suffix.lower() == ".exe":
            body = _ps_replace_exe(downloaded, app_dir / exe_name, pid)
        else:
            body = _ps_replace_folder(downloaded, app_dir, exe_name, pid)

        # PowerShell 5.1 只认带 BOM 的 UTF-8，没 BOM 会按系统代码页读，中文路径就成了问号。
        script.write_text(body, encoding="utf-8-sig", errors="replace")
        return script

    @staticmethod
    def launch_script(script: Path) -> None:
        """无窗口地跑更新脚本，父进程随后退出也不影响它。"""
        script = Path(script)
        if script.suffix.lower() == ".bat":
            argv = ["cmd", "/c", str(script)]
        else:
            argv = [
                "powershell",
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
                str(script),
            ]
        flags = getattr(subprocess, "CREATE_NO_WINDOW", 0) | getattr(subprocess, "DETACHED_PROCESS", 0)
        subprocess.Popen(
            argv,
            cwd=str(script.parent),
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            close_fds=True,
            creationflags=flags,
        )


def _ps_quote(path: Path | str) -> str:
    """PowerShell 单引号字符串里只要把单引号翻倍。"""
    return str(path).replace("'", "''")


def _ps_head(kind: str, pid: int) -> str:
    return (
        "$ErrorActionPreference = 'Stop'\n"
        "$log = Join-Path $env:TEMP 'IndexTranslate-update.log'\n"
        "function Write-Log([string]$message) {\n"
        "    $line = '{0} {1}' -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $message\n"
        "    Add-Content -LiteralPath $log -Value $line -Encoding UTF8\n"
        "}\n"
        "function Invoke-WithRetry([scriptblock]$action) {\n"
        "    for ($i = 0; $i -lt 20; $i++) {\n"
        "        try { & $action; return } catch { Start-Sleep -Milliseconds 300 }\n"
        "    }\n"
        "    & $action\n"
        "}\n"
        f"Write-Log '{kind} update start'\n"
        # $pid 是 PowerShell 的保留自动变量，不能拿来存我们的目标进程号
        f"$waitPid = {pid}\n"
        "try {\n"
        "    while (Get-Process -Id $waitPid -ErrorAction SilentlyContinue) {\n"
        "        Start-Sleep -Milliseconds 300\n"
        "    }\n"
    )


def _ps_tail(app_dir: Path, exe_name: str) -> str:
    exe = app_dir / exe_name
    return (
        "} catch {\n"
        "    Write-Log ('FAILED: ' + $_.Exception.Message)\n"
        "} finally {\n"
        f"    Start-Sleep -Milliseconds 500\n"
        f"    $exe = '{_ps_quote(exe)}'\n"
        "    try {\n"
        f"        if (Test-Path -LiteralPath $exe) {{\n"
        f"            Start-Process -FilePath $exe -WorkingDirectory '{_ps_quote(app_dir)}'\n"
        "            Write-Log 'relaunched'\n"
        "        } else {\n"
        "            Write-Log 'executable missing after update, cannot relaunch'\n"
        "        }\n"
        "    } catch {\n"
        "        Write-Log ('relaunch FAILED: ' + $_.Exception.Message)\n"
        "    }\n"
        # 重启失败也必须把脚本删掉，否则下次更新会在同目录留下旧脚本
        "    Start-Sleep -Milliseconds 1500\n"
        "    Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue\n"
        "}\n"
    )


def _ps_replace_folder(archive: Path, app_dir: Path, exe_name: str, pid: int) -> str:
    unpack = archive.parent / "update-unpack"
    return (
        _ps_head("folder", pid)
        + f"    $archive = '{_ps_quote(archive)}'\n"
        f"    $target = '{_ps_quote(app_dir)}'\n"
        f"    $unpack = '{_ps_quote(unpack)}'\n"
        "    if (Test-Path -LiteralPath $unpack) {\n"
        "        Remove-Item -LiteralPath $unpack -Recurse -Force -ErrorAction SilentlyContinue\n"
        "    }\n"
        "    Expand-Archive -LiteralPath $archive -DestinationPath $unpack -Force\n"
        "    $src = $unpack\n"
        "    $inner = Get-ChildItem -LiteralPath $unpack -Directory | Select-Object -First 1\n"
        "    if ($inner) { $src = $inner.FullName }\n"
        "    robocopy $src $target /E /NFL /NDL /NJH /NJS /R:3 /W:2 | Out-Null\n"
        "    if ($LASTEXITCODE -ge 8) { throw \"robocopy 失败，退出码 $LASTEXITCODE\" }\n"
        "    Write-Log 'files copied'\n"
        "    Remove-Item -LiteralPath $unpack -Recurse -Force -ErrorAction SilentlyContinue\n"
        "    Remove-Item -LiteralPath $archive -Force -ErrorAction SilentlyContinue\n"
        "    Write-Log 'folder update ok'\n"
        + _ps_tail(app_dir, exe_name)
    )


def _ps_replace_exe(downloaded: Path, target: Path, pid: int) -> str:
    stage = downloaded.with_suffix(".new")
    app_dir = target.parent
    return (
        _ps_head("onefile", pid)
        + f"    $download = '{_ps_quote(downloaded)}'\n"
        f"    $target = '{_ps_quote(target)}'\n"
        f"    $stage = '{_ps_quote(stage)}'\n"
        "    Copy-Item -LiteralPath $download -Destination $stage -Force\n"
        "    Invoke-WithRetry { Move-Item -LiteralPath $stage -Destination $target -Force }\n"
        "    Write-Log 'executable replaced'\n"
        "    Remove-Item -LiteralPath $download -Force -ErrorAction SilentlyContinue\n"
        "    Write-Log 'onefile update ok'\n"
        + _ps_tail(app_dir, target.name)
    )
