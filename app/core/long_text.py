"""Index-Nailong context policy. Budget includes instructions and the glossary."""
from __future__ import annotations

import json

from .config import LONG_MODEL
from .models import EngineError

CONTEXT = 262144
MAX_OUTPUT = 131072
TEXT_ONLY = "Index-Nailong-9B 仅支持文本，请切换模型后翻译图片。"

# Leave room for translated text, glossary, instructions and retryable units of work.
DOCUMENT_CHARS = 48000


def output_budget(prompt: str, requested: int | None = None) -> int:
    # Estimate conservatively without bundling the model tokenizer. Reserve template space.
    estimate = sum(1 if ord(c) < 128 else 2 if ord(c) <= 65535 else 4 for c in prompt)
    remaining = CONTEXT - estimate - 2048
    if remaining < 1024:
        raise EngineError("长文上下文不足，请缩短原文或术语表。")
    if requested is not None:
        if type(requested) is not int or not 0 < requested <= min(remaining, MAX_OUTPUT):
            raise EngineError(f"当前长文的 max_tokens 需在 1 到 {min(remaining, MAX_OUTPUT)} 之间。")
        return requested
    return min(remaining, MAX_OUTPUT, max(4096, len(prompt) * 2 + 1024))


def prepare_long_payload(payload: dict) -> None:
    if payload.get("model") != LONG_MODEL:
        return
    messages = payload.get("messages")
    if not isinstance(messages, list) or not messages:
        raise EngineError("messages 需要包含文本消息。")
    for message in messages:
        content = message.get("content") if isinstance(message, dict) else None
        if isinstance(content, str):
            continue
        if not isinstance(content, list) or not all(
            isinstance(part, dict) and part.get("type") in ("text", "input_text") for part in content
        ):
            raise EngineError(TEXT_ONLY)
    prompt = json.dumps(messages, ensure_ascii=False)
    if "max_completion_tokens" in payload and "max_tokens" in payload:
        raise EngineError("max_tokens 和 max_completion_tokens 只能指定一个。")
    field = "max_completion_tokens" if "max_completion_tokens" in payload else "max_tokens"
    payload[field] = output_budget(prompt, payload.get(field))
