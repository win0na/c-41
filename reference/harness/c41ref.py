#!/usr/bin/env python3
"""Command line entry point for the public PV6 Phase 0 reference harness."""

from __future__ import annotations

import argparse
import getpass
import os
import sys
from pathlib import Path
from typing import Any

_HARNESS_DIR = Path(__file__).resolve().parent
if str(_HARNESS_DIR) not in sys.path:
    sys.path.insert(0, str(_HARNESS_DIR))

import gate  # noqa: E402
import manifest  # noqa: E402
import probes  # noqa: E402
import rea  # noqa: E402
import strict_json  # noqa: E402
from store import RestrictedStore, RestrictedStoreError  # noqa: E402

_REPO_ROOT = _HARNESS_DIR.parents[1]
_DEFAULT_STORE_REL = Path(".local/share/c41-reference-store")


def _default_store_path() -> Path:
    override = os.environ.get("C41_REFERENCE_STORE")
    if override:
        return Path(override)
    return Path.home() / _DEFAULT_STORE_REL


def _open_store(args: argparse.Namespace) -> RestrictedStore:
    root = args.store if getattr(args, "store", None) else _default_store_path()
    return RestrictedStore.init(root, repo_root=_REPO_ROOT)


def _write_catalog(path: Path, catalog: dict[str, Any]) -> None:
    text = strict_json.dumps(catalog, indent=2) + "\n"
    data = text.encode("utf-8")
    try:
        existing = path.read_bytes()
    except FileNotFoundError:
        path.write_bytes(data)
        return
    if existing != data:
        raise FileExistsError(f"existing catalog differs: {path}")


def _cmd_init_store(args: argparse.Namespace) -> int:
    store = _open_store(args)
    try:
        store.ensure_dirs(
            "rea-status",
            "phase0",
            "builds",
            "exports",
            "manifests",
            "reference-matrix",
        )
    finally:
        store.close()
    print(store.root)
    return 0


def _cmd_capture_rea(args: argparse.Namespace) -> int:
    store = _open_store(args)
    try:
        snapshot = rea.capture_rea_snapshot()
        rel_path = f"rea-status/{snapshot['status_report_sha256']}.json"
        snapshot["session_evidence"] = rel_path
        if store.exists(rel_path):
            existing = strict_json.load_bytes(
                store.read_bytes(rel_path), source=rel_path
            )
            if existing != snapshot:
                raise FileExistsError(
                    f"existing REA snapshot differs: {rel_path}"
                )
        else:
            store.write_json(rel_path, snapshot)
    finally:
        store.close()
    print(
        strict_json.dumps(
            {
                "version": snapshot["version"],
                "status_report_sha256": snapshot["status_report_sha256"],
                "session_evidence": snapshot["session_evidence"],
                "tool_versions": snapshot["tool_versions"],
            },
            indent=2,
        )
    )
    return 0


def _read_snapshot(path_arg: str, store: RestrictedStore) -> dict[str, Any]:
    path = Path(path_arg)
    if path.exists():
        return strict_json.load_path(path)
    try:
        raw = store.read_bytes(path_arg)
    except (RestrictedStoreError, FileNotFoundError) as exc:
        raise FileNotFoundError(f"REA snapshot not found: {path_arg}") from exc
    return strict_json.load_bytes(raw, source=path_arg)


def _cmd_gate_candidate(args: argparse.Namespace) -> int:
    store = _open_store(args)
    try:
        if args.snapshot:
            snapshot = _read_snapshot(args.snapshot, store)
            if not isinstance(snapshot, dict):
                raise ValueError("REA snapshot must be a JSON object")
            rea_sha = snapshot.get("status_report_sha256")
            if not isinstance(rea_sha, str):
                raise ValueError("REA snapshot has no status_report_sha256")
        elif args.rea_sha:
            rea_sha = args.rea_sha
        else:
            raise ValueError("pass --snapshot or --rea-sha")

        record = gate.create_candidate_gate_record(
            args.permission_reference,
            args.counsel_rule_version,
            {
                "path": str(store.root),
                "access_control": "0700 owner-only directory, 0600 files",
            },
            rea_sha,
            operator=args.operator or getpass.getuser(),
            gate_id=args.gate_id,
        )
        rel_path = "phase0/gate-record.candidate.json"
        if store.exists(rel_path):
            raise FileExistsError(f"candidate gate record already exists: {rel_path}")
        store.write_json(rel_path, record)
    finally:
        store.close()
    print(rel_path)
    print("status: candidate; the Phase 0 gate remains open")
    return 0


def _cmd_validate_gate(args: argparse.Namespace) -> int:
    record = gate.validate_gate_record(
        args.path, verify_files=not args.skip_files
    )
    print(
        strict_json.dumps(
            {
                "status": record["status"],
                "permission_reference": record["permission_reference"],
                "counsel_rule_version": record["counsel_rule_version"],
                "build_manifests": len(record["build_manifests"]),
                "approved_reference_set": len(record["approved_reference_set"]),
            },
            indent=2,
        )
    )
    if record["status"] == "candidate":
        print("gate is not approved")
    elif record["status"] == "waived":
        print("gate is waived by recorded user direction")
    return 0


def _cmd_validate_build_pin(args: argparse.Namespace) -> int:
    pin = gate.validate_build_pin(args.path)
    print(f"valid build pin: {pin['build_id']}")
    return 0


def _cmd_validate_manifest(args: argparse.Namespace) -> int:
    data = manifest.validate_manifest(args.path)
    if args.gate:
        record = gate.require_approved_gate(args.gate)
        if data["permission_reference"] != record["permission_reference"]:
            raise ValueError("manifest permission_reference does not match gate")
        if data["counsel_rule_version"] != record["counsel_rule_version"]:
            raise ValueError("manifest counsel_rule_version does not match gate")
    print(f"valid manifest: {data['artifact_id']}")
    return 0


def _cmd_generate_probes(args: argparse.Namespace) -> int:
    out_dir = Path(args.output)
    out_dir.mkdir(parents=True, exist_ok=True)
    catalog = probes.generate_probe_set(out_dir, probes=args.probe or None)
    _write_catalog(out_dir / "probe-catalog.json", catalog)
    print(
        f"generated {len(catalog['probes'])} probes in {out_dir}; "
        f"catalog: {out_dir / 'probe-catalog.json'}"
    )
    return 0


def _cmd_matrix_run(args: argparse.Namespace) -> int:
    import matrix  # imported lazily so the rest of the harness works independently

    store = _open_store(args)
    try:
        if args.snapshot:
            snapshot = _read_snapshot(args.snapshot, store)
        else:
            raise ValueError("pass --snapshot")
        result = matrix.run_matrix(
            args.matrix,
            gate_path=args.gate,
            store=store,
            snapshot=snapshot,
            operator=args.operator or getpass.getuser(),
            command_template=args.command,
            work_root=args.work_root,
            created_utc=args.created_utc,
        )
    finally:
        store.close()
    print(
        strict_json.dumps(
            {
                "coverage": result.get("coverage"),
                "manifests": result.get("manifests"),
            },
            indent=2,
        )
    )
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="c41ref",
        description="PV6 Phase 0 reference harness commands",
    )
    sub = parser.add_subparsers(dest="command", required=True)

    init_store = sub.add_parser("init-store", help="create the private restricted store")
    init_store.add_argument("--store", help="explicit restricted store path")
    init_store.set_defaults(func=_cmd_init_store)

    capture = sub.add_parser("capture-rea", help="capture and store the REA status snapshot")
    capture.add_argument("--store", help="explicit restricted store path")
    capture.set_defaults(func=_cmd_capture_rea)

    candidate = sub.add_parser(
        "init-gate-candidate", help="write the private candidate gate record"
    )
    candidate.add_argument("--store", help="explicit restricted store path")
    candidate.add_argument("--snapshot", help="REA snapshot path or store-relative path")
    candidate.add_argument("--rea-sha", help="REA status report sha256")
    candidate.add_argument(
        "--permission-reference",
        default="PENDING-SIGNED-PERMISSION",
    )
    candidate.add_argument(
        "--counsel-rule-version",
        default="PENDING-COUNSEL-RULES",
    )
    candidate.add_argument("--operator")
    candidate.add_argument("--gate-id")
    candidate.set_defaults(func=_cmd_gate_candidate)

    validate_gate = sub.add_parser("validate-gate", help="validate a gate record")
    validate_gate.add_argument("path")
    validate_gate.add_argument(
        "--skip-files", action="store_true", help="skip referenced file hash checks"
    )
    validate_gate.set_defaults(func=_cmd_validate_gate)

    validate_pin = sub.add_parser("validate-build-pin", help="validate one build pin")
    validate_pin.add_argument("path")
    validate_pin.set_defaults(func=_cmd_validate_build_pin)

    validate_manifest = sub.add_parser(
        "validate-manifest", help="validate a reference manifest"
    )
    validate_manifest.add_argument("path")
    validate_manifest.add_argument("--gate", help="approved or waived gate record path")
    validate_manifest.set_defaults(func=_cmd_validate_manifest)

    gen = sub.add_parser("generate-probes", help="generate deterministic synthetic probes")
    gen.add_argument("--output", required=True, help="explicit output directory")
    gen.add_argument(
        "--probe",
        action="append",
        help="probe id to generate; repeat for a subset; omit for all",
    )
    gen.set_defaults(func=_cmd_generate_probes)

    matrix_run = sub.add_parser("matrix-run", help="run export-matrix rows")
    matrix_run.add_argument("--matrix", required=True)
    matrix_run.add_argument("--gate", required=True)
    matrix_run.add_argument("--snapshot", required=True)
    matrix_run.add_argument("--store", help="explicit restricted store path")
    matrix_run.add_argument("--operator")
    matrix_run.add_argument("--created-utc")
    matrix_run.add_argument("--work-root")
    matrix_run.add_argument(
        "--command",
        nargs=argparse.REMAINDER,
        required=True,
        help="argv template using placeholders such as <input> and <output>; pass as the final option",
    )
    matrix_run.set_defaults(func=_cmd_matrix_run)

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        return int(args.func(args))
    except (
        ValueError,
        OSError,
        FileNotFoundError,
        FileExistsError,
        strict_json.StrictJSONError,
        gate.GateError,
        manifest.ManifestError,
        RestrictedStoreError,
    ) as exc:
        print(f"c41ref: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
