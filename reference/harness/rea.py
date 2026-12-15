"""REA status capture, verification, and snapshot helpers."""

from __future__ import annotations

import hashlib
import os
import re
import subprocess
from pathlib import Path
from typing import Any, Callable, Iterable, Mapping, Sequence

try:
    from . import strict_json
except ImportError:  # pragma: no cover - direct module import path
    import strict_json


STATUS_COMMAND = ("anix", "rea", "status", "--json")
VERSION_COMMAND = ("rea", "--version")

_VERSION_RE = re.compile(
    r"(?<![0-9A-Za-z])[0-9]+\.[0-9]+(?:\.[0-9]+)*(?:[-+][0-9A-Za-z.-]+)?"
)
_SUMMARY_VERSION_RE = re.compile(
    r"(?<![0-9A-Za-z._/-])"
    r"[0-9]+\.[0-9]+(?:\.[0-9]+)*(?:[-+][0-9A-Za-z.-]+)?"
    r"(?![0-9A-Za-z/_-])"
)
_SECRET_KEY_RE = re.compile(
    r"(?:secret|token|password|passwd|credential|authorization|cookie|api[-_]?key|private[-_]?key|license[-_]?key)",
    re.IGNORECASE,
)


class ReaError(ValueError):
    """Base error for REA status and snapshot failures."""


class ReaStatusError(ReaError, strict_json.StrictJSONError):
    """Raised when the REA status report or REA version is unhealthy or malformed."""


def _sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _sanitize_json(value: Any) -> Any:
    if isinstance(value, dict):
        result: dict[str, Any] = {}
        for key, item in value.items():
            if not isinstance(key, str):
                raise ReaStatusError("status report object keys must be strings")
            if _SECRET_KEY_RE.search(key):
                result[key] = "<redacted>"
            else:
                result[key] = _sanitize_json(item)
        return result
    if isinstance(value, list):
        return [_sanitize_json(item) for item in value]
    return value


def _extract_check_version(check: Mapping[str, Any]) -> str:
    for key in ("version", "tool_version", "installed_version"):
        value = check.get(key)
        if isinstance(value, str) and value.strip():
            return value.strip()
    tool = check.get("tool")
    if isinstance(tool, dict):
        value = tool.get("version")
        if isinstance(value, str) and value.strip():
            return value.strip()
    metadata = check.get("metadata")
    if isinstance(metadata, dict):
        value = metadata.get("version")
        if isinstance(value, str) and value.strip():
            return value.strip()
    for key in ("summary", "detail"):
        value = check.get(key)
        if isinstance(value, str) and value.strip():
            match = _SUMMARY_VERSION_RE.search(value)
            if match is not None:
                return match.group(0)
    summary = check.get("summary")
    if isinstance(summary, str) and summary.strip():
        return summary.strip()
    detail = check.get("detail")
    if isinstance(detail, str) and detail.strip():
        return detail.strip()
    return "unknown"


def _check_name(check: Mapping[str, Any], index: int) -> str:
    for key in ("name", "check", "id", "tool"):
        value = check.get(key)
        if isinstance(value, str) and value.strip():
            return value.strip()
        if key == "tool" and isinstance(value, dict):
            nested = value.get("name")
            if isinstance(nested, str) and nested.strip():
                return nested.strip()
    return f"check-{index + 1}"


def _parse_checks(report: Mapping[str, Any]) -> list[tuple[str, Mapping[str, Any]]]:
    if "checks" not in report:
        raise ReaStatusError("REA status report is missing checks")
    raw_checks = report["checks"]
    parsed: list[tuple[str, Mapping[str, Any]]] = []
    if isinstance(raw_checks, list):
        if not raw_checks:
            raise ReaStatusError("REA status report has no checks")
        for index, item in enumerate(raw_checks):
            if not isinstance(item, dict):
                raise ReaStatusError(f"REA status check {index} is not an object")
            if "status" not in item:
                raise ReaStatusError(f"REA status check {index} has no status")
            parsed.append((_check_name(item, index), item))
    elif isinstance(raw_checks, dict):
        if not raw_checks:
            raise ReaStatusError("REA status report has no checks")
        for index, (name, item) in enumerate(raw_checks.items()):
            if not isinstance(name, str) or not name.strip():
                raise ReaStatusError("REA status check name must be non-empty text")
            if not isinstance(item, dict):
                raise ReaStatusError(f"REA status check {name!r} is not an object")
            if "status" not in item:
                raise ReaStatusError(f"REA status check {name!r} has no status")
            parsed.append((name.strip(), item))
    else:
        raise ReaStatusError("REA status report checks must be a list or object")

    seen: set[str] = set()
    for name, item in parsed:
        duplicate = name in seen
        if duplicate:
            raise ReaStatusError(f"duplicate REA status check name {name!r}")
        seen.add(name)
        status = item.get("status")
        if status != "ok":
            raise ReaStatusError(
                f"REA status check {name!r} is not ok: {status!r}"
            )
    return parsed


def snapshot_from_status_report(
    raw: bytes | bytearray | memoryview,
    rea_version: str,
    workflow_config: Mapping[str, Any] | None,
    *,
    session_evidence: str | None = None,
) -> dict[str, Any]:
    """Verify a raw status report and return a hashable REA snapshot."""
    if not isinstance(raw, (bytes, bytearray, memoryview)):
        raise TypeError("raw status report must be raw bytes")
    raw_bytes = bytes(raw)
    if not isinstance(rea_version, str) or not rea_version.strip():
        raise ReaStatusError("REA version must be non-empty text")
    version = rea_version.strip()

    if workflow_config is None:
        workflow: dict[str, Any] = {}
    elif isinstance(workflow_config, Mapping):
        workflow = dict(workflow_config)
    else:
        raise ReaStatusError("workflow_config must be an object or None")
    try:
        strict_json.validate_json_value(workflow)
    except strict_json.StrictJSONError as exc:
        raise ReaStatusError(f"workflow_config is not strict JSON: {exc}") from exc

    try:
        report = strict_json.load_bytes(raw_bytes, source="anix rea status --json")
    except strict_json.StrictJSONError as exc:
        raise ReaStatusError(f"invalid REA status report JSON: {exc}") from exc
    if not isinstance(report, dict):
        raise ReaStatusError("REA status report must be a JSON object")
    if report.get("ok") is not True:
        raise ReaStatusError(f"REA status report is not ok: {report.get('ok')!r}")
    exit_code = report.get("exit_code")
    if isinstance(exit_code, bool) or not isinstance(exit_code, int) or exit_code != 0:
        raise ReaStatusError(
            f"REA status report exit_code must be 0, got {exit_code!r}"
        )

    checks = _parse_checks(report)
    tool_summaries: dict[str, Any] = {}
    tool_versions: dict[str, str] = {}
    for name, check in checks:
        tool_summaries[name] = _sanitize_json(check)
        tool_versions[name] = _extract_check_version(check)

    report_hash = _sha256_hex(raw_bytes)
    if session_evidence is not None:
        if not isinstance(session_evidence, str) or not session_evidence.strip():
            raise ReaStatusError("session_evidence must be non-empty text")
        evidence = session_evidence.strip()
    else:
        report_evidence = report.get("session_evidence")
        if isinstance(report_evidence, str) and report_evidence.strip():
            evidence = report_evidence.strip()
        else:
            evidence = f"rea-status-report:sha256:{report_hash}"

    snapshot = {
        "version": version,
        "status_report_sha256": report_hash,
        "status_report_byte_length": len(raw_bytes),
        "ok": True,
        "exit_code": 0,
        "tool_summaries": tool_summaries,
        "tool_versions": tool_versions,
        "workflow_config": workflow,
        "workflow_config_sha256": strict_json.canonical_sha256(workflow),
        "session_evidence": evidence,
    }
    strict_json.validate_json_value(snapshot)
    return snapshot


def _hash_file(path: Path) -> dict[str, Any]:
    data = path.read_bytes()
    return {"sha256": _sha256_hex(data), "byte_length": len(data)}


def _collect_tree_hashes(
    root_path: Path,
    prefix: str | None,
    output: dict[str, Any],
) -> None:
    if root_path.is_file():
        key = prefix if prefix is not None else str(root_path)
        output[key] = _hash_file(root_path)
        return
    if not root_path.is_dir():
        return
    prefix_value = prefix if prefix is not None else root_path.name
    for file_path in sorted(root_path.rglob("*")):
        if not file_path.is_file():
            continue
        relative = file_path.relative_to(root_path).as_posix()
        key = f"{prefix_value}/{relative}" if prefix_value else relative
        output[key] = _hash_file(file_path)


def collect_workflow_config_hashes(
    opencode_config_paths: Sequence[str | os.PathLike[str]] | None = None,
    rea_skill_paths: Sequence[str | os.PathLike[str]] | None = None,
) -> dict[str, Any]:
    """Hash workflow configuration files without embedding their contents."""
    if opencode_config_paths is None:
        home = Path.home()
        config_paths = [
            home / ".config" / "opencode" / "opencode.json",
            home / ".config" / "opencode" / "opencode.jsonc",
        ]
    else:
        config_paths = [Path(path) for path in opencode_config_paths]
    if rea_skill_paths is None:
        home = Path.home()
        skill_paths = [
            home / ".config" / "opencode" / "skills" / "reverse-engineer-anything"
        ]
    else:
        skill_paths = [Path(path) for path in rea_skill_paths]

    opencode_hashes: dict[str, Any] = {}
    for path in config_paths:
        updated: dict[str, Any] = {}
        _collect_tree_hashes(path, None, updated)
        opencode_hashes.update(updated)

    skill_hashes: dict[str, Any] = {}
    for path in skill_paths:
        updated = {}
        _collect_tree_hashes(path, path.name, updated)
        skill_hashes.update(updated)

    result = {
        "opencode_config": opencode_hashes,
        "rea_skills": skill_hashes,
    }
    return result


def _normalize_command_result(result: Any) -> tuple[int, bytes, bytes]:
    if isinstance(result, tuple) and len(result) in (2, 3):
        if len(result) == 2:
            returncode, stdout = result
            stderr = b""
        else:
            returncode, stdout, stderr = result
    else:
        returncode = getattr(result, "returncode", None)
        stdout = getattr(result, "stdout", None)
        stderr = getattr(result, "stderr", b"")
    if isinstance(returncode, bool) or not isinstance(returncode, int):
        raise ReaStatusError("command runner did not return an integer exit code")
    if not isinstance(stdout, (bytes, bytearray, memoryview)):
        raise ReaStatusError("command runner stdout must be raw bytes")
    if stderr is None:
        stderr = b""
    if not isinstance(stderr, (bytes, bytearray, memoryview)):
        raise ReaStatusError("command runner stderr must be raw bytes")
    return returncode, bytes(stdout), bytes(stderr)


def _run_command(
    command: Sequence[str],
    runner: Callable[[list[str]], Any] | None,
    *,
    cwd: str | os.PathLike[str] | None = None,
) -> tuple[int, bytes, bytes]:
    args = list(command)
    if runner is None:
        completed = subprocess.run(
            args,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=False,
            cwd=cwd,
        )
        result: Any = completed
    else:
        result = runner(args)
    return _normalize_command_result(result)


def _parse_rea_version(stdout: bytes) -> str:
    try:
        text = stdout.decode("utf-8").strip()
    except UnicodeDecodeError as exc:
        raise ReaStatusError("rea --version output is not valid UTF-8") from exc
    if not text:
        raise ReaStatusError("rea --version returned empty output")
    match = _VERSION_RE.search(text)
    if match is None:
        raise ReaStatusError(f"could not parse REA version from {text!r}")
    return match.group(0)


def capture_rea_snapshot(
    runner: Callable[[list[str]], Any] | None = None,
    *,
    cwd: str | os.PathLike[str] | None = None,
    opencode_config_paths: Sequence[str | os.PathLike[str]] | None = None,
    rea_skill_paths: Sequence[str | os.PathLike[str]] | None = None,
    status_command: Sequence[str] = STATUS_COMMAND,
    version_command: Sequence[str] = VERSION_COMMAND,
) -> dict[str, Any]:
    """Run REA status and version commands and return the verified snapshot."""
    returncode, stdout, stderr = _run_command(status_command, runner, cwd=cwd)
    if returncode != 0:
        detail = stderr.decode("utf-8", errors="replace").strip()
        suffix = f": {detail[:400]}" if detail else ""
        raise ReaStatusError(
            f"anix rea status --json exited with {returncode}{suffix}"
        )

    version_returncode, version_stdout, version_stderr = _run_command(
        version_command, runner, cwd=cwd
    )
    if version_returncode != 0:
        detail = version_stderr.decode("utf-8", errors="replace").strip()
        suffix = f": {detail[:400]}" if detail else ""
        raise ReaStatusError(f"rea --version exited with {version_returncode}{suffix}")
    rea_version = _parse_rea_version(version_stdout)
    workflow_config = collect_workflow_config_hashes(
        opencode_config_paths=opencode_config_paths,
        rea_skill_paths=rea_skill_paths,
    )
    return snapshot_from_status_report(stdout, rea_version, workflow_config)
