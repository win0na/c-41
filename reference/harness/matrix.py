"""Export-matrix driver for Phase 0 reference exports.

The driver validates a strict JSON matrix against an approved or waived gate record and a
pinned build, runs one command per available row without a shell, stores each
output exclusively in the restricted store, and writes one manifest per
available row plus one coverage record for every row.
"""

from __future__ import annotations

import copy
import datetime as _datetime
import hashlib
import os
import re
import stat
import subprocess
import tempfile
from collections.abc import Mapping, Sequence
from functools import lru_cache
from pathlib import Path
from typing import Any, Callable

try:
    from . import gate, manifest, schema, strict_json
    from .store import RestrictedStore
except ImportError:  # pragma: no cover - direct module import path
    import gate
    import manifest
    import schema
    import strict_json
    from store import RestrictedStore


_REFERENCE_DIR = Path(__file__).resolve().parents[1]
_READ_CHUNK = 1024 * 1024

_SHA256_RE = re.compile(r"^[0-9a-f]{64}$", re.ASCII)
_SAFE_COMPONENT_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]*$", re.ASCII)
_PLACEHOLDER_RE = re.compile(
    r"<(input|settings|output|row|row_id|build_id|cell|output_dir)>",
    re.ASCII,
)

_INPUT_KINDS = frozenset(
    {"synthetic-tiff", "synthetic-dng", "chart-capture", "film-scan", "other"}
)
_ALLOWED_TOP_KEYS = frozenset({"schema_version", "build_id", "rows"})
_ALLOWED_INPUT_KEYS = frozenset(
    {
        "path",
        "manifest_id",
        "kind",
        "sha256",
        "width",
        "height",
        "bit_depth",
        "color_space",
    }
)
_ALLOWED_ROW_KEYS = frozenset(
    {
        "row_id",
        "cell",
        "status",
        "input",
        "settings",
        "output_format",
        "color_space",
        "bit_depth",
        "output_filename",
        "xmp",
        "reason",
        "check",
        "evidence_sha256",
        "evidence_path",
    }
)
_AVAILABLE_ONLY_KEYS = frozenset(
    {
        "settings",
        "output_format",
        "color_space",
        "bit_depth",
        "output_filename",
        "xmp",
    }
)
_UNAVAILABLE_ONLY_KEYS = frozenset(
    {"reason", "check", "evidence_sha256", "evidence_path"}
)


class MatrixError(ValueError):
    """Base class for export-matrix failures."""


class MatrixValidationError(MatrixError):
    """Raised when matrix inputs, rows, or records are invalid."""


class MatrixExecutionError(MatrixError):
    """Raised when a row command fails or produces invalid output."""


def _utc_now() -> str:
    return _datetime.datetime.now(_datetime.timezone.utc).strftime(
        "%Y-%m-%dT%H:%M:%SZ"
    )


@lru_cache(maxsize=None)
def _load_coverage_schema() -> Any:
    return strict_json.load_path(_REFERENCE_DIR / "matrix-coverage.schema.json")


def _is_integer(value: Any) -> bool:
    return isinstance(value, int) and not isinstance(value, bool)


def _require_string(value: Any, label: str) -> str:
    if not isinstance(value, str) or not value:
        raise MatrixValidationError(f"{label} must be a non-empty string")
    return value


def _require_safe_component(value: Any, label: str) -> str:
    text = _require_string(value, label)
    if (
        "/" in text
        or "\\" in text
        or text in (".", "..")
        or ".." in text
        or _SAFE_COMPONENT_RE.fullmatch(text) is None
    ):
        raise MatrixValidationError(
            f"{label} must be a safe path component: {text!r}"
        )
    return text


def _require_sha256(value: Any, label: str) -> str:
    if not isinstance(value, str) or _SHA256_RE.fullmatch(value) is None:
        raise MatrixValidationError(
            f"{label} must be a lowercase 64-character sha256 hex digest"
        )
    return value


def _check_unknown_keys(value: Mapping[str, Any], allowed: frozenset[str], label: str) -> None:
    unknown = sorted(key for key in value if key not in allowed)
    if unknown:
        raise MatrixValidationError(
            f"{label}: unknown field(s): {', '.join(repr(key) for key in unknown)}"
        )


def _resolve_external_path(raw_path: str, base_dir: Path) -> str:
    if os.path.isabs(raw_path):
        return os.path.normpath(raw_path)
    return os.path.normpath(os.path.join(str(base_dir), raw_path))


def _read_all_fd(fd: int) -> bytes:
    chunks: list[bytes] = []
    while True:
        chunk = os.read(fd, _READ_CHUNK)
        if not chunk:
            break
        chunks.append(chunk)
    return b"".join(chunks)


def _hash_regular_file(
    path: str | os.PathLike[str],
    label: str,
    *,
    error_type: type[MatrixError] = MatrixValidationError,
) -> tuple[str, int]:
    raw = os.fspath(path)
    if not isinstance(raw, str):
        raise error_type(f"{label}: file path must be text")
    if not raw or "\x00" in raw:
        raise error_type(f"{label}: file path must be a non-empty path")
    try:
        fd = os.open(raw, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
    except OSError as exc:
        raise error_type(f"{label}: cannot open regular file {raw!r}: {exc}") from exc
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode):
            raise error_type(f"{label}: path is not a regular file: {raw!r}")
        hasher = hashlib.sha256()
        byte_length = 0
        while True:
            chunk = os.read(fd, _READ_CHUNK)
            if not chunk:
                break
            hasher.update(chunk)
            byte_length += len(chunk)
        return hasher.hexdigest(), byte_length
    finally:
        os.close(fd)


def _load_matrix_input(
    matrix: Any,
) -> tuple[dict[str, Any], Path]:
    if isinstance(matrix, Mapping):
        try:
            data = copy.deepcopy(dict(matrix))
            strict_json.validate_json_value(data, path="matrix")
        except strict_json.StrictJSONError as exc:
            raise MatrixValidationError(f"matrix is not strict JSON: {exc}") from exc
        return data, Path.cwd()
    if isinstance(matrix, (str, os.PathLike)):
        raw = os.fspath(matrix)
        if not isinstance(raw, str) or not raw or "\x00" in raw:
            raise MatrixValidationError("matrix path must be a non-empty path")
        matrix_path = Path(raw)
        try:
            data = strict_json.load_path(matrix_path)
        except strict_json.StrictJSONError as exc:
            raise MatrixValidationError(f"{matrix_path}: {exc}") from exc
        if not isinstance(data, dict):
            raise MatrixValidationError("matrix must be a JSON object")
        return data, matrix_path.resolve().parent
    raise MatrixValidationError("matrix must be a path or a JSON object mapping")


def _validate_input(
    raw_input: Any,
    *,
    row_id: str,
    base_dir: Path,
) -> dict[str, Any]:
    label = f"row {row_id!r} input"
    if not isinstance(raw_input, dict):
        raise MatrixValidationError(f"{label} must be a JSON object")
    _check_unknown_keys(raw_input, _ALLOWED_INPUT_KEYS, label)

    path_raw = _require_string(raw_input.get("path"), f"{label}.path")
    manifest_id = _require_string(
        raw_input.get("manifest_id"), f"{label}.manifest_id"
    )
    kind = raw_input.get("kind")
    if not isinstance(kind, str) or kind not in _INPUT_KINDS:
        raise MatrixValidationError(
            f"{label}.kind must be one of {sorted(_INPUT_KINDS)!r}"
        )

    resolved_path = _resolve_external_path(path_raw, base_dir)
    actual_sha256, _byte_length = _hash_regular_file(resolved_path, label)
    if "sha256" in raw_input:
        expected = _require_sha256(raw_input["sha256"], f"{label}.sha256")
        if expected != actual_sha256:
            raise MatrixValidationError(
                f"{label}.sha256 does not match input file: "
                f"expected {expected}, got {actual_sha256}"
            )

    result: dict[str, Any] = {
        "path": resolved_path,
        "manifest_id": manifest_id,
        "kind": kind,
        "sha256": actual_sha256,
    }
    for field in ("width", "height", "bit_depth"):
        if field in raw_input:
            value = raw_input[field]
            if not _is_integer(value) or value < 1:
                raise MatrixValidationError(
                    f"{label}.{field} must be a positive integer"
                )
            result[field] = value
    if "color_space" in raw_input:
        color_space = raw_input["color_space"]
        if not isinstance(color_space, str):
            raise MatrixValidationError(f"{label}.color_space must be a string")
        result["color_space"] = color_space
    return result


def _validate_settings(raw_settings: Any, row_id: str) -> dict[str, Any]:
    label = f"row {row_id!r} settings"
    if not isinstance(raw_settings, dict):
        raise MatrixValidationError(f"{label} must be a JSON object")
    try:
        strict_json.validate_json_value(raw_settings, path=label)
    except strict_json.StrictJSONError as exc:
        raise MatrixValidationError(f"{label} is not strict JSON: {exc}") from exc
    if "process_version" not in raw_settings:
        raise MatrixValidationError(f"{label}.process_version is required")
    process_version = raw_settings["process_version"]
    if not isinstance(process_version, str) or not process_version:
        raise MatrixValidationError(
            f"{label}.process_version must be a non-empty string"
        )
    try:
        settings_sha256 = strict_json.canonical_sha256(raw_settings)
        settings_bytes = strict_json.canonical_bytes(raw_settings)
    except strict_json.StrictJSONError as exc:
        raise MatrixValidationError(f"{label} is not canonical JSON: {exc}") from exc
    return {
        "settings": copy.deepcopy(raw_settings),
        "settings_sha256": settings_sha256,
        "settings_bytes": settings_bytes,
        "process_version": process_version,
    }


def _validate_safe_filename(value: Any, label: str) -> str:
    text = _require_string(value, label)
    if (
        "/" in text
        or "\\" in text
        or text in (".", "..")
        or ".." in text
        or "\x00" in text
        or _SAFE_COMPONENT_RE.fullmatch(text) is None
    ):
        raise MatrixValidationError(
            f"{label} must be a safe basename: {text!r}"
        )
    return text


def _default_output_filename(output_format: str) -> str:
    token = re.sub(r"[^a-z0-9]", "", output_format.lower())[:16] or "bin"
    return f"export.{token}"


def _validate_matrix_data(data: Any, base_dir: Path) -> dict[str, Any]:
    if not isinstance(data, dict):
        raise MatrixValidationError("matrix must be a JSON object")
    _check_unknown_keys(data, _ALLOWED_TOP_KEYS, "matrix")

    schema_version = data.get("schema_version")
    if not _is_integer(schema_version) or schema_version != 1:
        raise MatrixValidationError("matrix.schema_version must be 1")
    build_id = _require_safe_component(data.get("build_id"), "matrix.build_id")

    raw_rows = data.get("rows")
    if not isinstance(raw_rows, list) or not raw_rows:
        raise MatrixValidationError("matrix.rows must be a non-empty array")

    rows: list[dict[str, Any]] = []
    seen_ids: set[str] = set()
    for index, raw_row in enumerate(raw_rows):
        label = f"matrix.rows[{index}]"
        if not isinstance(raw_row, dict):
            raise MatrixValidationError(f"{label} must be a JSON object")
        _check_unknown_keys(raw_row, _ALLOWED_ROW_KEYS, label)

        row_id = _require_safe_component(raw_row.get("row_id"), f"{label}.row_id")
        if row_id in seen_ids:
            raise MatrixValidationError(f"duplicate row_id: {row_id!r}")
        seen_ids.add(row_id)
        cell = _require_string(raw_row.get("cell"), f"{label}.cell")
        status = raw_row.get("status")
        if status not in ("available", "unavailable"):
            raise MatrixValidationError(
                f"{label}.status must be 'available' or 'unavailable'"
            )

        if status == "available":
            for key in sorted(_UNAVAILABLE_ONLY_KEYS):
                if key in raw_row:
                    raise MatrixValidationError(
                        f"{label} available row must not contain {key!r}"
                    )
            for required in ("input", "settings", "output_format"):
                if required not in raw_row:
                    raise MatrixValidationError(
                        f"{label}.{required} is required for available rows"
                    )
            parsed_input = _validate_input(
                raw_row["input"], row_id=row_id, base_dir=base_dir
            )
            parsed_settings = _validate_settings(raw_row["settings"], row_id)
            output_format = _require_string(
                raw_row["output_format"], f"{label}.output_format"
            )
            color_space = None
            if "color_space" in raw_row:
                color_space = raw_row["color_space"]
                if not isinstance(color_space, str):
                    raise MatrixValidationError(
                        f"{label}.color_space must be a string"
                    )
            bit_depth = None
            if "bit_depth" in raw_row:
                bit_depth = raw_row["bit_depth"]
                if not _is_integer(bit_depth) or bit_depth < 1:
                    raise MatrixValidationError(
                        f"{label}.bit_depth must be a positive integer"
                    )
            if "output_filename" in raw_row:
                output_filename = _validate_safe_filename(
                    raw_row["output_filename"], f"{label}.output_filename"
                )
            else:
                output_filename = _default_output_filename(output_format)
            xmp = None
            if "xmp" in raw_row:
                xmp = raw_row["xmp"]
                if not isinstance(xmp, str):
                    raise MatrixValidationError(f"{label}.xmp must be a string")

            rows.append(
                {
                    "row_id": row_id,
                    "cell": cell,
                    "status": "available",
                    "raw_row": copy.deepcopy(raw_row),
                    "input": parsed_input,
                    "settings": parsed_settings["settings"],
                    "settings_sha256": parsed_settings["settings_sha256"],
                    "settings_bytes": parsed_settings["settings_bytes"],
                    "process_version": parsed_settings["process_version"],
                    "output_format": output_format,
                    "color_space": color_space,
                    "bit_depth": bit_depth,
                    "output_filename": output_filename,
                    "xmp": xmp,
                }
            )
            continue

        for key in sorted(_AVAILABLE_ONLY_KEYS):
            if key in raw_row:
                raise MatrixValidationError(
                    f"{label} unavailable row must not contain {key!r}"
                )
        if "input" in raw_row and not isinstance(raw_row["input"], dict):
            raise MatrixValidationError(f"{label}.input must be a JSON object")
        reason = _require_string(raw_row.get("reason"), f"{label}.reason")
        check = _require_string(raw_row.get("check"), f"{label}.check")

        evidence_sha256: str | None = None
        if "evidence_sha256" in raw_row:
            evidence_sha256 = _require_sha256(
                raw_row["evidence_sha256"], f"{label}.evidence_sha256"
            )
        if "evidence_path" in raw_row:
            evidence_path_raw = _require_string(
                raw_row["evidence_path"], f"{label}.evidence_path"
            )
            evidence_path = _resolve_external_path(evidence_path_raw, base_dir)
            computed_sha256, _byte_length = _hash_regular_file(
                evidence_path, f"{label}.evidence_path"
            )
            if evidence_sha256 is not None and computed_sha256 != evidence_sha256:
                raise MatrixValidationError(
                    f"{label}: evidence_sha256 does not match evidence_path"
                )
            evidence_sha256 = computed_sha256
        if evidence_sha256 is None:
            raise MatrixValidationError(
                f"{label}: unavailable row requires evidence_sha256 or evidence_path"
            )

        rows.append(
            {
                "row_id": row_id,
                "cell": cell,
                "status": "unavailable",
                "raw_row": copy.deepcopy(raw_row),
                "reason": reason,
                "check": check,
                "evidence_sha256": evidence_sha256,
            }
        )

    return {"build_id": build_id, "rows": rows}


def _read_pin_entry(entry: Mapping[str, Any], store: RestrictedStore, index: int) -> dict[str, Any]:
    label = f"gate build_manifests[{index}]"
    raw_path = entry.get("path")
    expected_sha256 = entry.get("sha256")
    if not isinstance(raw_path, str) or not raw_path:
        raise MatrixError(f"{label}: path must be a non-empty string")
    if not isinstance(expected_sha256, str):
        raise MatrixError(f"{label}: sha256 must be a string")

    if os.path.isabs(raw_path):
        if "\x00" in raw_path:
            raise MatrixError(f"{label}: path must not contain NUL")
        try:
            fd = os.open(raw_path, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC)
        except OSError as exc:
            raise MatrixError(
                f"{label}: cannot open build pin {raw_path!r}: {exc}"
            ) from exc
        try:
            info = os.fstat(fd)
            if not stat.S_ISREG(info.st_mode):
                raise MatrixError(
                    f"{label}: build pin is not a regular file: {raw_path!r}"
                )
            raw = _read_all_fd(fd)
        finally:
            os.close(fd)
    else:
        try:
            raw = store.read_bytes(raw_path)
        except (OSError, ValueError) as exc:
            raise MatrixError(
                f"{label}: cannot read build pin {raw_path!r} from store: {exc}"
            ) from exc

    actual_sha256 = hashlib.sha256(raw).hexdigest()
    if actual_sha256 != expected_sha256:
        raise MatrixError(
            f"{label}: build pin sha256 does not match referenced file"
        )
    try:
        pin_data = strict_json.load_bytes(raw, source=str(raw_path))
        return gate.validate_build_pin(pin_data)
    except (strict_json.StrictJSONError, gate.GateError, schema.SchemaError) as exc:
        raise MatrixError(f"{label}: invalid build pin: {exc}") from exc


def _find_build_pin(
    record: Mapping[str, Any], build_id: str, store: RestrictedStore
) -> dict[str, Any]:
    entries = record.get("build_manifests")
    if not isinstance(entries, list):
        raise MatrixError("approved or waived gate record is missing build_manifests")
    matches: list[dict[str, Any]] = []
    for index, entry in enumerate(entries):
        if not isinstance(entry, Mapping):
            raise MatrixError(f"gate build_manifests[{index}] must be an object")
        entry_build_id = entry.get("build_id")
        if entry_build_id is not None and entry_build_id != build_id:
            continue
        pin = _read_pin_entry(entry, store, index)
        if pin.get("build_id") != build_id:
            if entry_build_id is None:
                continue
            raise MatrixError(
                f"gate build_manifests[{index}]: build_id does not match build pin"
            )
        matches.append(pin)
    if not matches:
        raise MatrixError(
            f"approved or waived gate has no build pin matching build_id {build_id!r}"
        )
    if len(matches) > 1:
        raise MatrixError(
            f"approved or waived gate has multiple build pins matching build_id {build_id!r}"
        )
    return matches[0]


def _check_pin_alignment(
    record: Mapping[str, Any], pin: Mapping[str, Any]
) -> None:
    for field in (
        "permission_reference",
        "counsel_rule_version",
        "rea_status_report_sha256",
    ):
        if pin.get(field) != record.get(field):
            raise MatrixError(
                f"build pin {field} does not match the approved or waived gate record"
            )


def _require_approved_store(
    store: RestrictedStore, gate_path: Any
) -> dict[str, Any]:
    if not isinstance(store, RestrictedStore):
        raise MatrixError("target store must be a RestrictedStore")
    record = gate.require_approved_gate(gate_path)
    gate_store_path = record["restricted_store"]["path"]
    if os.path.realpath(gate_store_path) != os.path.realpath(store.root):
        raise MatrixError(
            "approved or waived gate restricted_store.path does not match the target store"
        )
    return record


def _validate_command_template(command_template: Any) -> list[str]:
    if isinstance(command_template, (str, bytes, bytearray)) or not isinstance(
        command_template, Sequence
    ):
        raise MatrixValidationError(
            "command_template must be a non-empty sequence of argv strings"
        )
    template = list(command_template)
    if not template:
        raise MatrixValidationError(
            "command_template must contain at least one argv element"
        )
    for index, element in enumerate(template):
        if not isinstance(element, str) or not element:
            raise MatrixValidationError(
                f"command_template[{index}] must be a non-empty string"
            )
        if "\x00" in element:
            raise MatrixValidationError(
                f"command_template[{index}] must not contain NUL"
            )
    if not any("<output>" in element for element in template):
        raise MatrixValidationError(
            "command_template must contain the <output> placeholder"
        )
    return template


def _substitute_command(
    template: Sequence[str], values: Mapping[str, str]
) -> list[str]:
    return [
        _PLACEHOLDER_RE.sub(lambda match: values[match.group(1)], element)
        for element in template
    ]


def _outcome_detail(outcome: Any) -> str:
    parts: list[str] = []
    for name in ("stdout", "stderr"):
        value = getattr(outcome, name, None)
        if value is None:
            continue
        if isinstance(value, (bytes, bytearray)):
            text = bytes(value).decode("utf-8", errors="replace")
        elif isinstance(value, str):
            text = value
        else:
            continue
        text = text.strip()
        if text:
            if len(text) > 500:
                text = text[:500] + "..."
            parts.append(f"{name}: {text}")
    if not parts:
        return ""
    return " (" + "; ".join(parts) + ")"


def _exit_code_for_outcome(outcome: Any, row_id: str) -> int:
    if outcome is None:
        return 0
    if isinstance(outcome, bool):
        raise MatrixExecutionError(
            f"row {row_id!r}: runner returned an invalid exit status"
        )
    if isinstance(outcome, int):
        return outcome
    code = getattr(outcome, "returncode", None)
    if isinstance(code, int) and not isinstance(code, bool):
        return code
    raise MatrixExecutionError(
        f"row {row_id!r}: runner returned an unsupported result"
    )


def _run_row_command(
    row_id: str,
    argv: Sequence[str],
    cwd: str,
    runner: Callable[[list[str], str], Any] | None,
) -> None:
    if runner is not None:
        if not callable(runner):
            raise MatrixValidationError("runner must be callable or None")
        try:
            outcome = runner(list(argv), cwd)
        except Exception as exc:
            raise MatrixExecutionError(
                f"row {row_id!r}: runner raised: {exc}"
            ) from exc
        code = _exit_code_for_outcome(outcome, row_id)
        if code != 0:
            raise MatrixExecutionError(
                f"row {row_id!r}: runner exited with status {code}"
                f"{_outcome_detail(outcome)}"
            )
        return

    try:
        completed = subprocess.run(
            list(argv),
            cwd=cwd,
            capture_output=True,
            check=False,
        )
    except OSError as exc:
        raise MatrixExecutionError(
            f"row {row_id!r}: cannot start driver command: {exc}"
        ) from exc
    if completed.returncode != 0:
        raise MatrixExecutionError(
            f"row {row_id!r}: driver command exited with status "
            f"{completed.returncode}{_outcome_detail(completed)}"
        )


def _verify_output(
    output_path: Path, output_dir: Path, row_id: str
) -> tuple[str, int]:
    try:
        info = os.lstat(output_path)
    except OSError as exc:
        raise MatrixExecutionError(
            f"row {row_id!r}: command did not create output file {output_path}: {exc}"
        ) from exc
    if stat.S_ISLNK(info.st_mode):
        raise MatrixExecutionError(
            f"row {row_id!r}: output file must not be a symlink"
        )
    if not stat.S_ISREG(info.st_mode):
        raise MatrixExecutionError(
            f"row {row_id!r}: output path is not a regular file"
        )
    if info.st_size <= 0:
        raise MatrixExecutionError(
            f"row {row_id!r}: output file must be non-empty"
        )
    try:
        entries = [entry.name for entry in output_dir.iterdir()]
    except OSError as exc:
        raise MatrixExecutionError(
            f"row {row_id!r}: cannot inspect output directory: {exc}"
        ) from exc
    if entries != [output_path.name]:
        raise MatrixExecutionError(
            f"row {row_id!r}: output directory must contain only "
            f"{output_path.name!r}, found {sorted(entries)!r}"
        )
    return _hash_regular_file(
        output_path,
        f"row {row_id!r} output",
        error_type=MatrixExecutionError,
    )


def _output_rel(build_id: str, row_id: str, filename: str) -> str:
    return f"reference-exports/{build_id}/{row_id}/{filename}"


def _manifest_rel(build_id: str, row_id: str) -> str:
    return f"manifests/{build_id}/{row_id}.json"


def _coverage_rel(build_id: str) -> str:
    return f"reference-matrix/{build_id}/coverage.json"


def _preflight_store_paths(
    store: RestrictedStore,
    rows: Sequence[Mapping[str, Any]],
    build_id: str,
) -> None:
    targets: list[str] = []
    for row in rows:
        if row["status"] == "available":
            targets.append(
                _output_rel(build_id, row["row_id"], row["output_filename"])
            )
            targets.append(_manifest_rel(build_id, row["row_id"]))
    targets.append(_coverage_rel(build_id))
    for rel_path in targets:
        if store.exists(rel_path):
            raise FileExistsError(
                f"restricted store path already exists: {rel_path}"
            )


def _build_manifest_input(row: Mapping[str, Any]) -> dict[str, Any]:
    parsed_input = row["input"]
    input_record: dict[str, Any] = {
        "sha256": parsed_input["sha256"],
        "kind": parsed_input["kind"],
        "probe": parsed_input["manifest_id"],
    }
    for field in ("width", "height", "bit_depth", "color_space"):
        if field in parsed_input:
            input_record[field] = parsed_input[field]
    return input_record


def _build_manifest_settings(
    row: Mapping[str, Any], argv: Sequence[str]
) -> dict[str, Any]:
    settings_record: dict[str, Any] = {
        "sha256": row["settings_sha256"],
        "process_version": row["process_version"],
        "export_matrix_row": row["row_id"],
        "driver_command": list(argv),
    }
    if row.get("xmp") is not None:
        settings_record["xmp"] = row["xmp"]
    return settings_record


def _build_manifest_output(
    row: Mapping[str, Any], output_sha256: str, byte_length: int
) -> dict[str, Any]:
    output_record: dict[str, Any] = {
        "sha256": output_sha256,
        "format": row["output_format"],
        "restricted": True,
        "byte_length": byte_length,
    }
    if row.get("color_space") is not None:
        output_record["color_space"] = row["color_space"]
    if row.get("bit_depth") is not None:
        output_record["bit_depth"] = row["bit_depth"]
    return output_record


def run_matrix(
    matrix: Any,
    *,
    gate_path: Any,
    store: RestrictedStore,
    snapshot: Mapping[str, Any],
    operator: str,
    command_template: Sequence[str],
    runner: Callable[[list[str], str], Any] | None = None,
    work_root: str | os.PathLike[str] | None = None,
    created_utc: str | None = None,
) -> dict[str, Any]:
    """Run all available export-matrix rows and write manifests and coverage."""
    if not isinstance(store, RestrictedStore):
        raise MatrixError("target store must be a RestrictedStore")
    if not isinstance(snapshot, Mapping):
        raise MatrixValidationError("snapshot must be a mapping")
    operator_text = _require_string(operator, "operator")
    template = _validate_command_template(command_template)
    if created_utc is None:
        timestamp = _utc_now()
    else:
        timestamp = _require_string(created_utc, "created_utc")
        try:
            schema.validate(
                timestamp, {"type": "string", "format": "date-time"}
            )
        except schema.SchemaError as exc:
            raise MatrixValidationError(
                f"created_utc is not a valid date-time: {exc}"
            ) from exc
    if runner is not None and not callable(runner):
        raise MatrixValidationError("runner must be callable or None")

    record = _require_approved_store(store, gate_path)

    data, base_dir = _load_matrix_input(matrix)
    validated = _validate_matrix_data(data, base_dir)
    build_id = validated["build_id"]
    rows = validated["rows"]

    pin = _find_build_pin(record, build_id, store)
    _check_pin_alignment(record, pin)
    app = copy.deepcopy(dict(pin["app"]))
    app["build_id"] = build_id
    environment = copy.deepcopy(dict(pin["environment"]))
    environment["license_environment"] = pin["license_environment"]

    _preflight_store_paths(store, rows, build_id)

    work_root_arg: str | None = None
    if work_root is not None:
        raw_work_root = os.fspath(work_root)
        if not isinstance(raw_work_root, str) or not raw_work_root:
            raise MatrixValidationError("work_root must be a non-empty path")
        work_path = Path(raw_work_root)
        try:
            work_path.mkdir(parents=True, exist_ok=True)
        except OSError as exc:
            raise MatrixExecutionError(
                f"cannot create work_root {raw_work_root!r}: {exc}"
            ) from exc
        if not work_path.is_dir():
            raise MatrixExecutionError("work_root must be a directory")
        work_root_arg = str(work_path.resolve())

    staged_rows: list[dict[str, Any]] = []
    coverage_rows: list[dict[str, Any]] = []

    with tempfile.TemporaryDirectory(
        prefix="c41-matrix-", dir=work_root_arg
    ) as temp_dir:
        temp_root = Path(temp_dir)
        for row in rows:
            row_id = row["row_id"]
            if row["status"] == "unavailable":
                coverage_rows.append(
                    {
                        "row_id": row_id,
                        "cell": row["cell"],
                        "status": "unavailable",
                        "reason": row["reason"],
                        "check": row["check"],
                        "evidence_sha256": row["evidence_sha256"],
                    }
                )
                continue

            row_dir = temp_root / row_id
            row_dir.mkdir(mode=0o700)
            settings_path = row_dir / "settings.json"
            row_path = row_dir / "row.json"
            settings_path.write_bytes(row["settings_bytes"])
            row_path.write_bytes(strict_json.canonical_bytes(row["raw_row"]))
            output_dir = row_dir / "output"
            output_dir.mkdir(mode=0o700)
            output_path = output_dir / row["output_filename"]

            values = {
                "input": row["input"]["path"],
                "settings": str(settings_path),
                "output": str(output_path),
                "row": str(row_path),
                "row_id": row_id,
                "build_id": build_id,
                "cell": row["cell"],
                "output_dir": str(output_dir),
            }
            argv = _substitute_command(template, values)
            if any(not isinstance(arg, str) or not arg for arg in argv):
                raise MatrixValidationError(
                    f"row {row_id!r}: command_template produced an empty argv element"
                )
            _run_row_command(row_id, argv, str(row_dir), runner)
            output_sha256, output_byte_length = _verify_output(
                output_path, output_dir, row_id
            )
            output_rel = _output_rel(
                build_id, row_id, row["output_filename"]
            )
            manifest_rel = _manifest_rel(build_id, row_id)
            staged_rows.append(
                {
                    "row": row,
                    "argv": argv,
                    "output_path": str(output_path),
                    "output_rel": output_rel,
                    "output_sha256": output_sha256,
                    "output_byte_length": output_byte_length,
                    "manifest_rel": manifest_rel,
                }
            )
            coverage_rows.append(
                {
                    "row_id": row_id,
                    "cell": row["cell"],
                    "status": "exported",
                    "manifest_id": manifest_rel,
                    "output_sha256": output_sha256,
                }
            )

        manifests: list[dict[str, Any]] = []
        manifest_paths: dict[str, str] = {}
        output_paths: dict[str, str] = {}
        for stage in staged_rows:
            row = stage["row"]
            manifest_data = manifest.build_manifest(
                gate_input=record,
                rea_snapshot=snapshot,
                artifact_id=f"{build_id}/{row['row_id']}",
                kind="reference-export",
                operator=operator_text,
                app=app,
                environment=environment,
                input=_build_manifest_input(row),
                settings=_build_manifest_settings(row, stage["argv"]),
                outputs=[
                    _build_manifest_output(
                        row,
                        stage["output_sha256"],
                        stage["output_byte_length"],
                    )
                ],
                created_utc=timestamp,
            )
            stage["manifest"] = manifest_data
            manifests.append(manifest_data)
            manifest_paths[row["row_id"]] = stage["manifest_rel"]
            output_paths[row["row_id"]] = stage["output_rel"]

        coverage = {
            "schema_version": 1,
            "build_id": build_id,
            "generated_utc": timestamp,
            "rows": coverage_rows,
        }
        try:
            schema.validate(coverage, _load_coverage_schema())
        except schema.SchemaError as exc:
            raise MatrixValidationError(
                f"matrix coverage record failed validation: {exc}"
            ) from exc

        _require_approved_store(store, gate_path)
        _preflight_store_paths(store, rows, build_id)

        for stage in staged_rows:
            stored = manifest.write_restricted_file(
                store,
                stage["output_rel"],
                stage["output_path"],
                gate_path,
            )
            if (
                stored.get("sha256") != stage["output_sha256"]
                or stored.get("byte_length") != stage["output_byte_length"]
            ):
                raise MatrixExecutionError(
                    f"row {stage['row']['row_id']!r}: stored output hash or "
                    "byte length changed"
                )
        for stage in staged_rows:
            manifest.write_manifest(
                store,
                stage["manifest_rel"],
                stage["manifest"],
                gate_path,
            )
        coverage_path = _coverage_rel(build_id)
        manifest.write_restricted_bytes(
            store,
            coverage_path,
            strict_json.dumps_bytes(
                coverage, indent=2, trailing_newline=True
            ),
            gate_path,
        )

    return {
        "build_id": build_id,
        "manifests": manifests,
        "manifest_paths": manifest_paths,
        "output_paths": output_paths,
        "coverage": coverage,
        "coverage_path": coverage_path,
    }
