"""Strict JSON loading, dumping, and canonical hashing helpers.

Reference records are evidence. This module fails closed on duplicate object
keys, non-finite numbers, non-UTF-8 input, and other JSON extensions that
Python's default json module accepts silently.
"""

from __future__ import annotations

import hashlib
import json
import math
import os
from pathlib import Path
from typing import Any


class StrictJSONError(ValueError):
    """Raised when input or output is not strict, interoperable JSON."""


def _reject_constant(token: str) -> None:
    raise StrictJSONError(f"non-finite JSON constant is not allowed: {token}")


def _no_duplicate_keys(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    result: dict[str, Any] = {}
    for key, value in pairs:
        if key in result:
            raise StrictJSONError(f"duplicate JSON object key: {key!r}")
        result[key] = value
    return result


def _path_for_message(path: str, key: str) -> str:
    return f"{path}.{key}" if key.isidentifier() else f"{path}[{key!r}]"


def validate_json_value(value: Any, *, path: str = "$") -> None:
    """Reject values that strict JSON cannot represent faithfully."""
    if value is None or isinstance(value, bool):
        return
    if isinstance(value, str):
        try:
            value.encode("utf-8")
        except UnicodeEncodeError as exc:
            raise StrictJSONError(f"{path}: string is not valid Unicode") from exc
        return
    if isinstance(value, int):
        return
    if isinstance(value, float):
        if not math.isfinite(value):
            raise StrictJSONError(f"{path}: non-finite number is not allowed")
        return
    if isinstance(value, list):
        for index, item in enumerate(value):
            validate_json_value(item, path=f"{path}[{index}]")
        return
    if isinstance(value, dict):
        for key, item in value.items():
            if not isinstance(key, str):
                raise StrictJSONError(
                    f"{path}: JSON object keys must be strings, got {type(key).__name__}"
                )
            try:
                key.encode("utf-8")
            except UnicodeEncodeError as exc:
                raise StrictJSONError(f"{path}: object key is not valid Unicode") from exc
            validate_json_value(item, path=_path_for_message(path, key))
        return
    raise StrictJSONError(
        f"{path}: value of type {type(value).__name__} is not JSON"
    )


def loads(data: str | bytes | bytearray | memoryview, *, source: str = "<input>") -> Any:
    """Parse strict JSON from text or UTF-8 bytes."""
    if isinstance(data, (bytes, bytearray, memoryview)):
        return load_bytes(bytes(data), source=source)
    if not isinstance(data, str):
        raise TypeError("strict_json.loads expects str or bytes-like input")
    try:
        value = json.loads(
            data,
            object_pairs_hook=_no_duplicate_keys,
            parse_constant=_reject_constant,
        )
    except StrictJSONError as exc:
        raise StrictJSONError(f"{source}: {exc}") from exc
    except (json.JSONDecodeError, UnicodeDecodeError) as exc:
        raise StrictJSONError(f"{source}: invalid JSON: {exc}") from exc
    try:
        validate_json_value(value)
    except StrictJSONError as exc:
        raise StrictJSONError(f"{source}: {exc}") from exc
    return value


def load_bytes(data: bytes | bytearray | memoryview, *, source: str = "<bytes>") -> Any:
    """Decode UTF-8 bytes strictly and parse strict JSON."""
    if not isinstance(data, (bytes, bytearray, memoryview)):
        raise TypeError("strict_json.load_bytes expects bytes-like input")
    raw = bytes(data)
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise StrictJSONError(f"{source}: input is not valid UTF-8: {exc}") from exc
    return loads(text, source=source)


def load_path(path: str | os.PathLike[str], *, max_bytes: int | None = None) -> Any:
    """Read a file as strict UTF-8 JSON."""
    file_path = Path(path)
    raw = file_path.read_bytes()
    if max_bytes is not None and len(raw) > max_bytes:
        raise StrictJSONError(
            f"{file_path}: input is {len(raw)} bytes, limit is {max_bytes}"
        )
    return load_bytes(raw, source=str(file_path))


def dumps(
    value: Any,
    *,
    indent: int | None = None,
    sort_keys: bool = False,
) -> str:
    """Serialize strict JSON, rejecting NaN, Infinity, and non-JSON values."""
    validate_json_value(value)
    try:
        return json.dumps(
            value,
            indent=indent,
            sort_keys=sort_keys,
            ensure_ascii=False,
            allow_nan=False,
        )
    except (TypeError, ValueError) as exc:
        raise StrictJSONError(f"cannot serialize strict JSON: {exc}") from exc


def dumps_bytes(
    value: Any,
    *,
    indent: int | None = None,
    sort_keys: bool = False,
    trailing_newline: bool = True,
) -> bytes:
    """Serialize strict JSON to UTF-8 bytes."""
    text = dumps(value, indent=indent, sort_keys=sort_keys)
    if trailing_newline:
        text += "\n"
    return text.encode("utf-8")


def canonical_dumps(value: Any) -> str:
    """Serialize a value to canonical compact JSON with sorted object keys."""
    validate_json_value(value)
    try:
        return json.dumps(
            value,
            sort_keys=True,
            separators=(",", ":"),
            ensure_ascii=False,
            allow_nan=False,
        )
    except (TypeError, ValueError) as exc:
        raise StrictJSONError(f"cannot serialize canonical JSON: {exc}") from exc


def canonical_bytes(value: Any) -> bytes:
    """Return canonical UTF-8 JSON bytes for a value."""
    return canonical_dumps(value).encode("utf-8")


def canonical_sha256(value: Any) -> str:
    """Return the SHA-256 of the canonical JSON encoding of a value."""
    return sha256_bytes(canonical_bytes(value))


canonical_hash = canonical_sha256


load = load_path


dump = dumps


def sha256_bytes(data: bytes | bytearray | memoryview) -> str:
    """Return the lowercase SHA-256 hex digest of exact bytes."""
    if not isinstance(data, (bytes, bytearray, memoryview)):
        raise TypeError("sha256_bytes expects bytes-like input")
    return hashlib.sha256(bytes(data)).hexdigest()
