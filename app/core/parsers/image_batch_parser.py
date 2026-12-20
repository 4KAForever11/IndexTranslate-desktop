"""多图批量解析器：一批图片 = 一个任务，导出为 Markdown / 纯文本汇总。

解析阶段只记录路径，绝不预读图片——真正的压缩与 Base64 由调度器消费到该单元时才做，
所以一次拖入 50 张大图也不会把内存顶起来。
"""

from __future__ import annotations

import csv
import hashlib
import json
import re
from pathlib import Path

from .base import (
    STATUS_DONE,
    BaseDocumentParser,
    ExportMode,
    TranslationUnit,
)

IMAGE_EXTS = (".png", ".jpg", ".jpeg", ".webp", ".bmp", ".gif")
_NUM = re.compile(r"(\d+)")


def natural_key(path: Path | str) -> tuple:
    """按文件名里的数字自然排序：page2 < page10。"""
    name = Path(path).name.lower()
    return tuple(
        (0, int(part)) if part.isdigit() else (1, part) for part in _NUM.split(name)
    )


class ImageBatchParser(BaseDocumentParser):
    parser_id = "image_batch"
    display_name = "多图批量"
    supported_exts = IMAGE_EXTS

    def parse(self, file_paths: list[Path]) -> list[TranslationUnit]:
        ordered = sorted((Path(p) for p in file_paths), key=natural_key)
        units: list[TranslationUnit] = []
        for index, path in enumerate(ordered):
            units.append(
                TranslationUnit(
                    unit_index=index,
                    source_text="",
                    image_path=str(path),
                    meta={
                        "file": str(path),
                        "location": path.name,
                        "natural_index": index,
                    },
                )
            )
        return units

    def export(
        self,
        original_paths: list[Path],
        units: list[TranslationUnit],
        output_path: Path,
        mode: ExportMode = "bilingual",
    ) -> Path:
        ordered = sorted(units, key=lambda u: u.unit_index)
        if output_path.suffix.lower() in (".csv", ".json"):
            return export_review(output_path, ordered)
        as_text = output_path.suffix.lower() == ".txt"
        if not output_path.suffix:
            output_path = output_path.with_suffix(".md")
            as_text = False
        lines: list[str] = []
        if not as_text:
            lines += ["# 图片翻译汇总", ""]
            lines.append(f"共 {len(ordered)} 张，导出模式：{mode}")
            lines.append("")

        for unit in ordered:
            image_path = Path(str(unit.image_path)) if unit.image_path else None
            name = image_path.name if image_path else f"图片 {unit.unit_index + 1}"
            if as_text:
                lines.append(f"== {name} ==")
                text = unit.translated_text if unit.status == STATUS_DONE else unit.error_msg or "（未翻译）"
                lines.append(text)
                lines.append("")
                continue

            lines.append(f"## {name}")
            if image_path is not None:
                if mode != "monolingual":
                    rel = _relative(image_path, output_path)
                    lines.append(f"![{name}]({rel})")
                else:
                    lines.append(f"> 源文件：`{name}`")
            if unit.status == STATUS_DONE and unit.translated_text.strip():
                lines.append("")
                lines.append(unit.translated_text)
            elif unit.error_msg:
                lines.append("")
                lines.append(f"> ⚠️ 失败：{unit.error_msg}")
            else:
                lines.append("")
                lines.append("> （未翻译）")
            lines.append("")

        output_path.parent.mkdir(parents=True, exist_ok=True)
        output_path.write_text("\n".join(lines).rstrip() + "\n", encoding="utf-8")
        return output_path


def _csv_cell(value: str) -> str:
    # Prevent spreadsheet formulas and preserve leading apostrophes on round-trip.
    return "'" + value if value.lstrip().startswith(("=", "+", "-", "@", "'")) else value


def _revision(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def export_review(path: Path, units: list[TranslationUnit], job_id: str = "") -> Path:
    rows = [
        dict(job_id=job_id, index=u.unit_index, image=str(u.image_path), source=u.source_text,
             translation=u.translated_text, status=u.status, error=u.error_msg,
             revision=_revision(u.translated_text))
        for u in sorted(units, key=lambda u: u.unit_index)
    ]
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.suffix.lower() == ".csv":
        with path.open("w", encoding="utf-8-sig", newline="") as stream:
            writer = csv.DictWriter(stream, fieldnames=(
                "job_id", "index", "image", "source", "translation", "status", "error", "revision"))
            writer.writeheader()
            for row in rows:
                writer.writerow({k: _csv_cell(str(v)) for k, v in row.items()})
    else:
        path.write_text(json.dumps(rows, ensure_ascii=False, indent=2), encoding="utf-8")
    return path


def read_review(path: Path, units: list[TranslationUnit], job_id: str) -> dict[int, str]:
    """Validate the entire file before allowing any database writes."""
    is_csv = path.suffix.lower() == ".csv"
    with path.open(encoding="utf-8-sig", newline="") as stream:
        if is_csv:
            reader = csv.DictReader(stream, strict=True)
            fields = reader.fieldnames or []
            if len(set(fields)) != len(fields):
                raise ValueError("CSV 列名重复")
            rows = list(reader)
        else:
            rows = json.load(stream)
    if not isinstance(rows, list) or len(rows) != len(units):
        raise ValueError("校对条数与图片任务不一致")
    expected = {str(u.unit_index): u for u in units}
    changes = {}
    for n, row in enumerate(rows, 1):
        if not isinstance(row, dict) or None in row or row.get("job_id") != job_id:
            raise ValueError(f"第 {n} 条任务标识或格式有误")
        unit = expected.pop(str(row.get("index")), None)
        if unit is None or not unit.is_image or row.get("image") != unit.image_path:
            raise ValueError(f"第 {n} 条序号重复或原图不匹配")
        text = row.get("translation")
        if not isinstance(text, str) or (unit.translated_text and not text.strip()):
            raise ValueError(f"第 {n} 条译文缺失或格式有误")
        if is_csv and text.startswith("'") and _csv_cell(text[1:]) == text:
            text = text[1:]
        if text == unit.translated_text or row.get("revision") == _revision(text):
            continue
        if row.get("revision") != _revision(unit.translated_text):
            raise ValueError(f"第 {n} 条本地译文已改变或版本信息缺失，请重新导出校对")
        if text.strip():
            changes[unit.unit_index] = text
    return changes


def _relative(image_path: Path, output_path: Path) -> str:
    import os

    try:
        rel = os.path.relpath(image_path, output_path.parent)
    except ValueError:  # 跨盘符
        return image_path.as_posix()
    return Path(rel).as_posix()
