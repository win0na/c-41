"""Reference manifest building, validation, and gated writing."""

from __future__ import annotations

import copy
import datetime as _datetime
import os
from functools import lru_cache
from pathlib import Path
from typing import Any, Mapping, Sequence

try:
    from . import gate, schema, strict_json
    from .store import RestrictedStore
except ImportError:  # pragma: no cover - direct module import path
    import gate
    import schema
    import strict_json
    from store import RestrictedStore


_REFERENCE_DIR = Path(__file__).resolve().parents[1]


class ManifestError(ValueError):
    """Base error for reference manifest failures."""


class ManifestValidationError(ManifestError):
    """Raised when manifest inputs or contents are invalid."""


class ManifestWriteError(ManifestError):
    """Raised when a manifest or restricted output cannot be written."""


@lru_cache(maxsize=None)
def _load_manifest_schema() -> Any:
    return strict_json.load_path(_REFERENCE_DIR / "manifest.schema.json")


def _utc_now() -> str:
    return _datetime.datetime.now(_datetime.timezone.utc).strftime(
        "%Y-%m-%dT%H:%M:%SZ"
    )


def _load_json_data(data_or_path: Mapping[str, Any] | str | os.PathLike[str]) -> Any:
    if isinstance(data_or_path, Mapping):
        value: Any = dict(data_or_path)
        strict_json.validate_json_value(value)
        return value
    if isinstance(data_or_path, (str, os.PathLike)):
        return strict_json.load_path(data_or_path)
    raise TypeError("expected a JSON object or a path")


def validate_manifest(
    data_or_path: Mapping[str, Any] | str | os.PathLike[str],
) -> dict[str, Any]:
    """Validate a manifest against manifest.schema.json and strict JSON rules."""
    manifest = _load_json_data(data_or_path)
    if not isinstance(manifest, dict):
        raise ManifestValidationError("manifest must be a JSON object")
    schema.validate(manifest, _load_manifest_schema())
    return manifest


def _load_gate_for_build(gate_input: Any) -> dict[str, Any]:
    if gate_input is None:
        raise ManifestValidationError("a gate record is required to build a manifest")
    record = gate.validate_gate_record(gate_input, verify_files=False)
    return record


def build_manifest(
    gate_input: Any = None,
    rea_snapshot: Mapping[str, Any] | None = None,
    *,
    gate: Any = None,
    gate_record: Any = None,
    gate_path: Any = None,
    snapshot: Mapping[str, Any] | None = None,
    rea_snapshot_data: Mapping[str, Any] | None = None,
    artifact_id: str | None = None,
    kind: str | None = None,
    operator: str | None = None,
    app: Mapping[str, Any] | None = None,
    environment: Mapping[str, Any] | None = None,
    input: Mapping[str, Any] | None = None,
    settings: Mapping[str, Any] | None = None,
    outputs: Sequence[Mapping[str, Any]] | None = None,
    restricted_store: Mapping[str, Any] | None = None,
    created_utc: str | None = None,
    metrics: Mapping[str, Any] | None = None,
    spec: Mapping[str, Any] | None = None,
) -> dict[str, Any]:
    """Build and validate a reference manifest from gate and REA snapshots."""
    gate_choice = gate_input
    if gate_choice is None:
        gate_choice = gate
    if gate_choice is None:
        gate_choice = gate_record
    if gate_choice is None:
        gate_choice = gate_path
    gate_data = _load_gate_for_build(gate_choice)

    snapshot_data = rea_snapshot
    if snapshot_data is None:
        snapshot_data = snapshot
    if snapshot_data is None:
        snapshot_data = rea_snapshot_data
    if not isinstance(snapshot_data, Mapping):
        raise ManifestValidationError("a REA snapshot is required to build a manifest")

    missing = [
        name
        for name, value in (
            ("artifact_id", artifact_id),
            ("kind", kind),
            ("operator", operator),
            ("app", app),
            ("environment", environment),
            ("input", input),
            ("settings", settings),
            ("outputs", outputs),
        )
        if value is None
    ]
    if missing:
        raise ManifestValidationError(
            f"build_manifest is missing required inputs: {', '.join(missing)}"
        )

    try:
        rea_section = {
            "version": snapshot_data["version"],
            "tool_versions": copy.deepcopy(snapshot_data["tool_versions"]),
            "status_report_sha256": snapshot_data["status_report_sha256"],
            "session_evidence": snapshot_data["session_evidence"],
        }
    except KeyError as exc:
        raise ManifestValidationError(
            f"REA snapshot is missing field {exc.args[0]!r}"
        ) from exc

    store_section = (
        copy.deepcopy(dict(restricted_store))
        if restricted_store is not None
        else copy.deepcopy(dict(gate_data["restricted_store"]))
    )

    manifest: dict[str, Any] = {
        "schema_version": 1,
        "artifact_id": artifact_id,
        "kind": kind,
        "created_utc": created_utc or _utc_now(),
        "operator": operator,
        "permission_reference": gate_data["permission_reference"],
        "counsel_rule_version": gate_data["counsel_rule_version"],
        "rea": rea_section,
        "app": copy.deepcopy(dict(app)),  # type: ignore[arg-type]
        "environment": copy.deepcopy(dict(environment)),  # type: ignore[arg-type]
        "input": copy.deepcopy(dict(input)),  # type: ignore[arg-type]
        "settings": copy.deepcopy(dict(settings)),  # type: ignore[arg-type]
        "outputs": [copy.deepcopy(dict(item)) for item in outputs],  # type: ignore[arg-type]
        "restricted_store": store_section,
    }
    if metrics is not None:
        manifest["metrics"] = copy.deepcopy(dict(metrics))
    if spec is not None:
        manifest["spec"] = copy.deepcopy(dict(spec))
    return validate_manifest(manifest)


def _normalized_path(path_value: str | os.PathLike[str]) -> Path:
    return Path(os.path.realpath(os.fspath(path_value)))


def _require_gate_for_store(
    store: RestrictedStore,
    gate_path: Mapping[str, Any] | str | os.PathLike[str],
) -> dict[str, Any]:
    if not isinstance(store, RestrictedStore):
        raise ManifestWriteError("target store must be a RestrictedStore")
    record = gate.require_approved_gate(gate_path)
    gate_store_path = record["restricted_store"]["path"]
    if _normalized_path(gate_store_path) != _normalized_path(store.root):
        raise ManifestWriteError(
            "approved or waived gate restricted_store.path does not match the target store"
        )
    return record


def write_manifest(
    store: RestrictedStore,
    rel_path: str | os.PathLike[str],
    manifest: Mapping[str, Any] | str | os.PathLike[str],
    gate_path: Mapping[str, Any] | str | os.PathLike[str],
) -> dict[str, Any]:
    """Validate and write a manifest only under an approved or waived matching gate."""
    record = _require_gate_for_store(store, gate_path)
    manifest_data = validate_manifest(manifest)
    if manifest_data["permission_reference"] != record["permission_reference"]:
        raise ManifestWriteError(
            "manifest permission_reference does not match the approved or waived gate"
        )
    if manifest_data["counsel_rule_version"] != record["counsel_rule_version"]:
        raise ManifestWriteError(
            "manifest counsel_rule_version does not match the approved or waived gate"
        )
    manifest_store = manifest_data["restricted_store"]["path"]
    if _normalized_path(manifest_store) != _normalized_path(record["restricted_store"]["path"]):
        raise ManifestWriteError(
            "manifest restricted_store.path does not match the approved or waived gate"
        )
    store.write_json(rel_path, manifest_data)
    return manifest_data


def write_restricted_file(
    store: RestrictedStore,
    rel_path: str | os.PathLike[str],
    source_path: str | os.PathLike[str],
    gate_path: Mapping[str, Any] | str | os.PathLike[str],
) -> dict[str, Any]:
    """Store a restricted reference output only under an approved or waived gate."""
    _require_gate_for_store(store, gate_path)
    return store.store_file(rel_path, source_path)


def write_restricted_output(
    store: RestrictedStore,
    rel_path: str | os.PathLike[str],
    source_path: str | os.PathLike[str],
    gate_path: Mapping[str, Any] | str | os.PathLike[str],
) -> dict[str, Any]:
    """Alias for write_restricted_file."""
    return write_restricted_file(store, rel_path, source_path, gate_path)


def write_restricted_bytes(
    store: RestrictedStore,
    rel_path: str | os.PathLike[str],
    data: bytes | bytearray | memoryview,
    gate_path: Mapping[str, Any] | str | os.PathLike[str],
) -> None:
    """Store restricted bytes only under an approved or waived gate."""
    _require_gate_for_store(store, gate_path)
    store.write_bytes(rel_path, data)
