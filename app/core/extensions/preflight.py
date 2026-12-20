"""Extension diagnostics. Never install downloaded bytes."""
import hashlib
import re
import tempfile
import time
from pathlib import Path
from urllib.parse import urlsplit

from ..api_client import new_client
from ..i18n import t as tr
from .catalog import CatalogEntry, CatalogError, _get, _mirror_url, parse_catalog


def probe_directory(root: Path) -> str:
    try:
        with tempfile.TemporaryDirectory(dir=root, prefix=".probe-") as folder:
            test = Path(folder) / "test"
            test.write_bytes(b"ok")
            test.rename(test.with_suffix(".tmp"))
        return tr("probe.writable")
    except PermissionError:
        return tr("probe.denied")
    except OSError as exc:
        return tr("probe.disk", reason=exc.strerror)


def probe_catalog(target: str, cancelled) -> list[str]:
    results = []
    for url in (target, _mirror_url(target)):
        if not url or cancelled():
            break
        start = time.monotonic()
        host = urlsplit(url).hostname or "catalog"
        try:
            response = _get(url, 5)
            if response.status_code != 200:
                status = f"HTTP {response.status_code}"
            else:
                entries = parse_catalog(response.content)
                missing = [e.id for e in entries if not re.fullmatch("[a-f0-9]{64}", e.sha256)]
                status = tr("probe.catalog", n=len(entries))
                if missing:
                    status += " · " + tr("probe.noHash", names=", ".join(missing[:5]))
        except (CatalogError, ValueError, TypeError):
            status = tr("probe.invalid")
        except Exception as exc:
            status = tr("probe.network", reason=type(exc).__name__)
        results.append(f"{host} · {round((time.monotonic() - start) * 1000)} ms · {status}")
    return results


def verify_package(entry: CatalogEntry, cancelled) -> str:
    if not re.fullmatch("[a-f0-9]{64}", entry.sha256):
        return tr("probe.noHash", names=entry.id)
    digest = hashlib.sha256()
    total = 0
    start = time.monotonic()
    with new_client(8) as client:
        with client.stream("GET", entry.url, follow_redirects=True) as response:
            if response.status_code != 200:
                return f"HTTP {response.status_code}"
            for data in response.iter_bytes():
                if cancelled():
                    return tr("update.cancelled")
                total += len(data)
                if total > (entry.size or 512 * 1024 * 1024):
                    return tr("probe.size")
                digest.update(data)
    if entry.size and total != entry.size:
        return tr("probe.size")
    if digest.hexdigest() != entry.sha256:
        return tr("probe.mismatch")
    speed = total / max(0.001, time.monotonic() - start) / 1048576
    return f"SHA-256 OK · {speed:.2f} MiB/s"


def probe_dependency(item) -> str:
    client = item.client()
    try:
        deps = client.ping(timeout=6).get("deps")
        if not isinstance(deps, dict):
            return tr("probe.unknown")
        missing = [key for key, ok in deps.items() if not ok]
        return tr("extensions.missing", deps=", ".join(missing)) if missing else "OK"
    except Exception as exc:
        return tr("extensions.probe", reason=str(exc)[:100])
    finally:
        client.stop()
