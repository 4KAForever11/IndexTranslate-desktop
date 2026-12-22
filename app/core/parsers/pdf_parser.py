"""Extract locally through the PDF sidecar and reflow long translations for print."""
from __future__ import annotations

from dataclasses import replace
from pathlib import Path
import unicodedata

from ..config import LONG_MODEL
from ..extensions.manifest import version_tuple
from .base import BaseDocumentParser, STATUS_DONE, TranslationUnit
from .markdown_parser import _split_text

PDF_ID = "ext-pdf-bilingual"
PDF_MIN_VERSION = "1.1.1"


def pdf_limit(model: str) -> int:
    return 12000 if model == LONG_MODEL else 2400


def split_unfinished(units, limit):
    """Keep reviewed translations intact when upgrading a pre-2.7.1 queue."""
    result = []
    for unit in units:
        if len(unit.source_text) <= limit or unit.status == STATUS_DONE:
            result.append(replace(unit, unit_index=len(result)))
            continue
        parts = _split_text(unit.source_text, limit)
        for i, text in enumerate(parts):
            meta = dict(unit.meta, location=f"{unit.location} · {i + 1}/{len(parts)}")
            if i:
                meta["empty_pages"] = []
            result.append(replace(unit, unit_index=len(result), source_text=text, meta=meta))
    return result


def needs_pdf_update(runtime):
    item = runtime.get(PDF_ID) if runtime else None
    return bool(item and version_tuple(item.manifest.version) < version_tuple(PDF_MIN_VERSION))


# Some PDF font maps encode ordinary Chinese characters as Kangxi radicals.
# Limit normalization to that range so formulas and styled numbers are untouched.
_RADICALS = {code: unicodedata.normalize("NFKC", chr(code)) for code in range(0x2F00, 0x2FD6)}


def translation_text(text: str) -> str:
    return text.translate(_RADICALS)


class PdfParser(BaseDocumentParser):
    parser_id = "pdf"
    display_name = "PDF"
    supported_exts = (".pdf",)

    def parse(self, file_paths, *, client=None, model=LONG_MODEL):
        if client is None:
            raise ValueError("请在扩展中心安装并启用「PDF 双语对照」。")
        units = []
        for path in file_paths:
            data = client.call("extract", {"path": str(path)}, timeout=180)
            pages = data.get("pages", [])
            limit = pdf_limit(model)
            chunks = []
            missing = []
            for page in pages:
                number = int(page["index"]) + 1
                texts = [b["text"].strip() for b in page["blocks"] if b["text"].strip()]
                if not texts:
                    missing.append(number)
                for block in texts:
                    for part in _split_text(block, limit):
                        if chunks and len(chunks[-1][2]) + 2 + len(part) <= limit:
                            chunks[-1][1] = number
                            chunks[-1][2] += "\n\n" + part
                        else:
                            chunks.append([number, number, part])
            if not chunks:
                raise ValueError("未提取到可翻译的正文。扫描件请先用 OCR 添加文字层。")
            for i, (start, end, text) in enumerate(chunks):
                span = str(start) if start == end else f"{start}–{end}"
                units.append(TranslationUnit(
                    unit_index=len(units), source_text=text,
                    context_hint="请连贯翻译整段文档，保留标题、段落和编号，保持全文术语一致。",
                    meta={"file": str(path), "location": f"第 {span} 页", "pages": len(pages),
                          "first": start, "last": end, "empty_pages": missing if not i else []},
                ))
        return units

    def export(self, original_paths, units, output_path, mode="bilingual"):
        if not units or any(u.status != STATUS_DONE or not u.translated_text.strip() for u in units):
            raise ValueError("仍有未完成的段落，请完成翻译后再导出 PDF。")
        target = Path(output_path)
        if target.suffix.lower() != ".pdf":
            target = Path(str(target) + ".pdf")
        if any(target.resolve() == Path(p).resolve() for p in original_paths):
            raise ValueError("请另选文件名，保留原始 PDF。")
        _write_pdf(target, units, mode == "bilingual")
        return target


def _write_pdf(path, units, bilingual):
    from PyQt6.QtCore import QIODevice, QRectF, QSaveFile, QSizeF
    from PyQt6.QtGui import QColor, QFont, QPageSize, QPainter, QPdfWriter, QTextDocument

    output = QSaveFile(str(path))
    if not output.open(QIODevice.OpenModeFlag.WriteOnly):
        raise OSError(output.errorString())
    writer = QPdfWriter(output)
    writer.setResolution(144)
    writer.setPageSize(QPageSize(QPageSize.PageSizeId.A4))
    painter = QPainter(writer)
    if not painter.isActive():
        raise OSError("无法创建 PDF")
    margin, gap = 44, 36
    width, height = writer.width() - margin * 2, writer.height() - 210
    col = (width - gap) / 2 if bilingual else width
    page = 0
    try:
        for unit in units:
            columns = [("译文", unit.translated_text)]
            if bilingual:
                columns.insert(0, ("原文", unit.source_text))
            docs = []
            for label, text in columns:
                doc = QTextDocument()
                doc.documentLayout().setPaintDevice(writer)
                doc.setDefaultFont(QFont("Microsoft YaHei", 10))
                doc.setPageSize(QSizeF(col, height))
                doc.setPlainText(text)
                docs.append((label, doc))
            for index in range(max(doc.pageCount() for _, doc in docs)):
                if page and not writer.newPage():
                    raise OSError("PDF 分页失败")
                page += 1
                painter.setFont(QFont("Microsoft YaHei", 9))
                painter.setPen(QColor("#19766c"))
                painter.drawLine(margin, 81, margin + width, 81)
                painter.drawText(margin, writer.height() - 46, f"IndexTranslate     /     {page}")
                for i, (label, doc) in enumerate(docs):
                    if index >= doc.pageCount():
                        continue
                    x = int(margin + (col + gap) * i)
                    painter.drawText(x, 60, f"{label}    {unit.location}")
                    painter.save()
                    painter.translate(x, 105 - index * height)
                    clip = QRectF(0, index * height, col, height)
                    painter.setClipRect(clip)
                    doc.drawContents(painter, clip)
                    painter.restore()
    finally:
        painter.end()
        del writer
    if not output.commit():
        raise OSError(output.errorString())
