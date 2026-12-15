"""Reference gate-record validation and approval helpers."""

from __future__ import annotations

import datetime as _datetime
import errno
import hashlib
import os
import stat
from functools import lru_cache
from pathlib import Path
from typing import Any, Mapping, Sequence

try:
    from . import schema, strict_json
except ImportError:  # pragma: no cover - direct module import path
    import schema
    import strict_json


_REFERENCE_DIR = Path(__file__).resolve().parents[1]
_DEFAULT_REPO_ROOT = Path(__file__).resolve().parents[2]
_READ_CHUNK = 1024 * 1024


class GateError(ValueError):
    """Base error for gate-record failures."""


class GateValidationError(GateError):
    """Raised when a gate record violates schema or business rules."""


class GateNotApprovedError(GateError):
    """Raised when an operation requires an approved gate record."""


@lru_cache(maxsize=None)
def _load_schema(name: str) -> Any:
    return strict_json.load_path(_REFERENCE_DIR / name)


def _utc_now() -> str:
    return _datetime.datetime.now(_datetime.timezone.utc).strftime(
        "%Y-%m-%dT%H:%M:%SZ"
    )


def _is_within(child: Path, parent: Path) -> bool:
    try:
        child.relative_to(parent)
    except ValueError:
        return False
    return True


def _path_overlaps_repo(raw_path: str, repo_root: Path | None = None) -> bool:
    candidate = Path(os.path.realpath(raw_path))
    repo = Path(os.path.realpath(repo_root or _DEFAULT_REPO_ROOT))
    return _is_within(candidate, repo) or _is_within(repo, candidate)


def _load_data(data_or_path: Mapping[str, Any] | str | os.PathLike[str]) -> Any:
    if isinstance(data_or_path, Mapping):
        value: Any = dict(data_or_path)
        strict_json.validate_json_value(value)
        return value
    if isinstance(data_or_path, (str, os.PathLike)):
        return strict_json.load_path(data_or_path)
    raise TypeError("expected a JSON object or a path")


def _read_regular_file_no_follow(
    path_label: str,
    *,
    source: str,
) -> bytes:
    fd: int | None = None
    try:
        fd = os.open(
            path_label,
            os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC,
        )
    except OSError as exc:
        if exc.errno == errno.ELOOP:
            raise GateValidationError(
                f"{source}: symlink is not allowed: {path_label!r}"
            ) from exc
        raise GateValidationError(
            f"{source}: cannot open referenced file {path_label!r}: {exc}"
        ) from exc
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode):
            raise GateValidationError(
                f"{source}: referenced path is not a regular file: {path_label!r}"
            )
        chunks: list[bytes] = []
        while True:
            chunk = os.read(fd, _READ_CHUNK)
            if not chunk:
                break
            chunks.append(chunk)
        return b"".join(chunks)
    finally:
        if fd is not None:
            os.close(fd)


def _read_referenced_file(
    raw_path: str,
    store_root: str,
    *,
    label: str,
    reject_repo: bool,
) -> bytes:
    if not isinstance(raw_path, str) or not raw_path or "\x00" in raw_path:
        raise GateValidationError(f"{label}: referenced path must be non-empty text")

    if os.path.isabs(raw_path):
        if reject_repo and _path_overlaps_repo(raw_path):
            raise GateValidationError(
                f"{label}: referenced file must stay outside the public repository"
            )
        return _read_regular_file_no_follow(raw_path, source=label)

    parts = raw_path.split("/")
    if any(part in ("", ".", "..") for part in parts):
        raise GateValidationError(
            f"{label}: relative reference path must be normalized relative to the store"
        )
    root_raw = os.path.abspath(store_root)
    if reject_repo and _path_overlaps_repo(root_raw):
        raise GateValidationError(
            f"{label}: restricted store must stay outside the public repository"
        )

    root_fd: int | None = None
    current_fd: int | None = None
    final_fd: int | None = None
    try:
        try:
            root_fd = os.open(
                root_raw,
                os.O_RDONLY
                | os.O_DIRECTORY
                | os.O_NOFOLLOW
                | os.O_CLOEXEC,
            )
        except OSError as exc:
            raise GateValidationError(
                f"{label}: cannot open restricted store {store_root!r}: {exc}"
            ) from exc
        current_fd = root_fd
        root_fd = None
        for part in parts[:-1]:
            try:
                next_fd = os.open(
                    part,
                    os.O_RDONLY
                    | os.O_DIRECTORY
                    | os.O_NOFOLLOW
                    | os.O_CLOEXEC,
                    dir_fd=current_fd,
                )
            except OSError as exc:
                raise GateValidationError(
                    f"{label}: cannot traverse store path {raw_path!r}: {exc}"
                ) from exc
            os.close(current_fd)
            current_fd = next_fd
        try:
            final_fd = os.open(
                parts[-1],
                os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC,
                dir_fd=current_fd,
            )
        except OSError as exc:
            if exc.errno == errno.ELOOP:
                raise GateValidationError(
                    f"{label}: symlink is not allowed in store path {raw_path!r}"
                ) from exc
            raise GateValidationError(
                f"{label}: cannot open referenced file {raw_path!r}: {exc}"
            ) from exc
        info = os.fstat(final_fd)
        if not stat.S_ISREG(info.st_mode):
            raise GateValidationError(
                f"{label}: referenced path is not a regular file: {raw_path!r}"
            )
        chunks: list[bytes] = []
        while True:
            chunk = os.read(final_fd, _READ_CHUNK)
            if not chunk:
                break
            chunks.append(chunk)
        return b"".join(chunks)
    finally:
        if final_fd is not None:
            os.close(final_fd)
        if current_fd is not None:
            os.close(current_fd)
        if root_fd is not None:
            os.close(root_fd)


def _sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def validate_build_pin(
    data_or_path: Mapping[str, Any] | str | os.PathLike[str],
) -> dict[str, Any]:
    """Validate one build-pin record against build-pin.schema.json."""
    data = _load_data(data_or_path)
    if not isinstance(data, dict):
        raise GateValidationError("build pin must be a JSON object")
    schema.validate(data, _load_schema("build-pin.schema.json"))
    return data


def _validate_approved_gate(record: dict[str, Any], *, verify_files: bool) -> None:
    permission_record = record.get("permission_record")
    counsel_record = record.get("counsel_record")
    if not isinstance(permission_record, dict):
        raise GateValidationError(
            "approved gate record requires a permission_record object"
        )
    if not isinstance(counsel_record, dict):
        raise GateValidationError(
            "approved gate record requires a counsel_record object"
        )
    if permission_record.get("signed") is not True:
        raise GateValidationError("permission_record must be signed")
    if counsel_record.get("signed") is not True:
        raise GateValidationError("counsel_record must be signed")
    if (
        permission_record.get("permission_reference")
        != record.get("permission_reference")
    ):
        raise GateValidationError(
            "permission_record permission_reference does not match gate record"
        )
    if (
        counsel_record.get("counsel_rule_version")
        != record.get("counsel_rule_version")
    ):
        raise GateValidationError(
            "counsel_record counsel_rule_version does not match gate record"
        )

    build_manifests = record.get("build_manifests")
    if not isinstance(build_manifests, list) or not build_manifests:
        raise GateValidationError(
            "approved gate record requires non-empty build_manifests"
        )
    approved_reference_set = record.get("approved_reference_set")
    if not isinstance(approved_reference_set, list) or not approved_reference_set:
        raise GateValidationError(
            "approved gate record requires non-empty approved_reference_set"
        )

    store_root = record["restricted_store"]["path"]
    if verify_files:
        if _path_overlaps_repo(store_root):
            raise GateValidationError(
                "restricted_store.path must stay outside the public repository"
            )

        permission_bytes = _read_referenced_file(
            permission_record["path"],
            store_root,
            label="permission_record",
            reject_repo=True,
        )
        permission_hash = _sha256_hex(permission_bytes)
        if permission_hash != permission_record["sha256"]:
            raise GateValidationError(
                "permission_record sha256 does not match referenced file"
            )

        counsel_bytes = _read_referenced_file(
            counsel_record["path"],
            store_root,
            label="counsel_record",
            reject_repo=True,
        )
        counsel_hash = _sha256_hex(counsel_bytes)
        if counsel_hash != counsel_record["sha256"]:
            raise GateValidationError(
                "counsel_record sha256 does not match referenced file"
            )

        for index, reference in enumerate(build_manifests):
            label = f"build_manifests[{index}]"
            raw = _read_referenced_file(
                reference["path"],
                store_root,
                label=label,
                reject_repo=False,
            )
            if _sha256_hex(raw) != reference["sha256"]:
                raise GateValidationError(
                    f"{label}: sha256 does not match referenced file"
                )
            try:
                pin_data = strict_json.load_bytes(raw, source=str(reference["path"]))
            except strict_json.StrictJSONError as exc:
                raise GateValidationError(
                    f"{label}: referenced build pin is not strict JSON: {exc}"
                ) from exc
            try:
                pin = validate_build_pin(pin_data)
            except schema.SchemaValidationError as exc:
                raise GateValidationError(
                    f"{label}: referenced build pin is invalid: {exc}"
                ) from exc
            ref_build_id = reference.get("build_id")
            if ref_build_id is not None and pin.get("build_id") != ref_build_id:
                raise GateValidationError(
                    f"{label}: build_id does not match referenced build pin"
                )


def _validate_waived_gate(record: dict[str, Any], *, verify_files: bool) -> None:
    waiver = record.get("user_directed_waiver")
    if not isinstance(waiver, dict):
        raise GateValidationError(
            "waived gate record requires a user_directed_waiver object"
        )
    if waiver.get("permission_record_status") != "ignored-by-user-direction":
        raise GateValidationError(
            "waived gate permission_record_status must be "
            "'ignored-by-user-direction'"
        )
    for field in ("directed_by", "directive", "recorded_utc"):
        if not isinstance(waiver.get(field), str) or not waiver[field]:
            raise GateValidationError(
                f"waived gate user_directed_waiver.{field} must be a non-empty string"
            )
    build_manifests = record.get("build_manifests")
    if not isinstance(build_manifests, list) or not build_manifests:
        raise GateValidationError(
            "waived gate record requires non-empty build_manifests"
        )
    store_root = record["restricted_store"]["path"]
    if not verify_files:
        return
    if _path_overlaps_repo(store_root):
        raise GateValidationError(
            "restricted_store.path must stay outside the public repository"
        )
    for index, reference in enumerate(build_manifests):
        label = f"build_manifests[{index}]"
        raw = _read_referenced_file(
            reference["path"],
            store_root,
            label=label,
            reject_repo=False,
        )
        if _sha256_hex(raw) != reference["sha256"]:
            raise GateValidationError(
                f"{label}: sha256 does not match referenced file"
            )
        try:
            pin_data = strict_json.load_bytes(raw, source=str(reference["path"]))
        except strict_json.StrictJSONError as exc:
            raise GateValidationError(
                f"{label}: referenced build pin is not strict JSON: {exc}"
            ) from exc
        try:
            pin = validate_build_pin(pin_data)
        except schema.SchemaValidationError as exc:
            raise GateValidationError(
                f"{label}: referenced build pin is invalid: {exc}"
            ) from exc
        ref_build_id = reference.get("build_id")
        if ref_build_id is not None and pin.get("build_id") != ref_build_id:
            raise GateValidationError(
                f"{label}: build_id does not match referenced build pin"
            )


def validate_gate_record(
    data_or_path: Mapping[str, Any] | str | os.PathLike[str],
    verify_files: bool = True,
) -> dict[str, Any]:
    """Validate a gate record against its schema and approval business rules."""
    record = _load_data(data_or_path)
    if not isinstance(record, dict):
        raise GateValidationError("gate record must be a JSON object")
    schema.validate(record, _load_schema("gate-record.schema.json"))
    status = record.get("status")
    if status not in ("candidate", "approved", "waived"):
        raise GateValidationError(f"unsupported gate status: {status!r}")
    if status == "approved":
        _validate_approved_gate(record, verify_files=verify_files)
    elif status == "waived":
        _validate_waived_gate(record, verify_files=verify_files)
    return record


def require_approved_gate(
    path: Mapping[str, Any] | str | os.PathLike[str],
) -> dict[str, Any]:
    """Validate a gate record allowed to perform reference writes.

    A gate is writable when it is either fully approved or explicitly waived by
    a recorded user direction. Candidate records never pass.
    """
    record = validate_gate_record(path, verify_files=True)
    status = record.get("status")
    if status not in ("approved", "waived"):
        raise GateNotApprovedError(
            f"gate record status is {status!r}, not 'approved' or 'waived'"
        )
    return record


_DEFAULT_ROLE_WALL = {
    "reference_role": (
        "Reference role works under the written Adobe permission and counsel "
        "rules, may inspect permitted ACR binaries and metadata, and produces "
        "written specifications, tolerances, and approved fixture manifests."
    ),
    "implementation_role": (
        "Implementation role reads only written specifications, public standards, "
        "public papers, own captures, and approved fixtures, and never opens "
        "Adobe binaries, installations, extracted profiles, model weights, or "
        "restricted reference stores."
    ),
}

_DEFAULT_ARTIFACT_HANDLING = {
    "restricted_artifacts": (
        "Restricted renders and private records stay in the approved restricted "
        "store with private permissions; only hashes or approved fixtures enter "
        "the public repository."
    ),
    "public_repository": (
        "No Adobe binaries, extracted profiles, model weights, or restricted "
        "reference renders are committed to the public repository."
    ),
}


def create_candidate_gate_record(
    permission_reference: str,
    counsel_rule_version: str,
    restricted_store: Mapping[str, Any],
    rea_status_report_sha256: str,
    *,
    operator: str | None = None,
    created_utc: str | None = None,
    gate_id: str | None = None,
    permission_record: Mapping[str, Any] | None = None,
    counsel_record: Mapping[str, Any] | None = None,
    role_wall: Mapping[str, Any] | None = None,
    artifact_handling: Mapping[str, Any] | None = None,
    build_manifests: Sequence[Mapping[str, Any]] = (),
    approved_reference_set: Sequence[Mapping[str, Any]] = (),
) -> dict[str, Any]:
    """Build a candidate gate record; it cannot make a record approved."""
    record: dict[str, Any] = {
        "schema_version": 1,
        "status": "candidate",
        "created_utc": created_utc or _utc_now(),
        "permission_reference": permission_reference,
        "counsel_rule_version": counsel_rule_version,
        "restricted_store": dict(restricted_store),
        "rea_status_report_sha256": rea_status_report_sha256,
        "role_wall": dict(role_wall if role_wall is not None else _DEFAULT_ROLE_WALL),
        "artifact_handling": dict(
            artifact_handling
            if artifact_handling is not None
            else _DEFAULT_ARTIFACT_HANDLING
        ),
        "build_manifests": [dict(item) for item in build_manifests],
        "approved_reference_set": [dict(item) for item in approved_reference_set],
    }
    if operator is not None:
        record["operator"] = operator
    if gate_id is not None:
        record["gate_id"] = gate_id
    if permission_record is not None:
        record["permission_record"] = dict(permission_record)
    if counsel_record is not None:
        record["counsel_record"] = dict(counsel_record)
    validate_gate_record(record, verify_files=False)
    return record


def create_waived_gate_record(
    permission_reference: str,
    counsel_rule_version: str,
    restricted_store: Mapping[str, Any],
    rea_status_report_sha256: str,
    waiver: Mapping[str, Any],
    *,
    operator: str | None = None,
    created_utc: str | None = None,
    gate_id: str | None = None,
    role_wall: Mapping[str, Any] | None = None,
    artifact_handling: Mapping[str, Any] | None = None,
    build_manifests: Sequence[Mapping[str, Any]] = (),
    approved_reference_set: Sequence[Mapping[str, Any]] = (),
) -> dict[str, Any]:
    """Build an explicitly user-waived gate record for reference work."""
    record: dict[str, Any] = {
        "schema_version": 1,
        "status": "waived",
        "created_utc": created_utc or _utc_now(),
        "permission_reference": permission_reference,
        "counsel_rule_version": counsel_rule_version,
        "restricted_store": dict(restricted_store),
        "rea_status_report_sha256": rea_status_report_sha256,
        "role_wall": dict(role_wall if role_wall is not None else _DEFAULT_ROLE_WALL),
        "artifact_handling": dict(
            artifact_handling
            if artifact_handling is not None
            else _DEFAULT_ARTIFACT_HANDLING
        ),
        "build_manifests": [dict(item) for item in build_manifests],
        "approved_reference_set": [dict(item) for item in approved_reference_set],
        "user_directed_waiver": dict(waiver),
    }
    if operator is not None:
        record["operator"] = operator
    if gate_id is not None:
        record["gate_id"] = gate_id
    validate_gate_record(record, verify_files=False)
    return record
