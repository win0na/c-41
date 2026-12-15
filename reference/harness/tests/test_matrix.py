"""Isolated tests for the Phase 0 export-matrix driver."""

from __future__ import annotations

import copy
import hashlib
import os
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

REFERENCE_DIR = Path(__file__).resolve().parents[2]
if str(REFERENCE_DIR) not in sys.path:
    sys.path.insert(0, str(REFERENCE_DIR))

from harness import gate, manifest, matrix, schema, strict_json  # noqa: E402
from harness.store import RestrictedStore  # noqa: E402


COMMAND_TEMPLATE = [
    "fake-driver",
    "--input",
    "<input>",
    "--settings",
    "<settings>",
    "--row",
    "<row>",
    "--row-id",
    "<row_id>",
    "--build-id",
    "<build_id>",
    "--cell",
    "<cell>",
    "--output-dir",
    "<output_dir>",
    "--output",
    "<output>",
]


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def option_value(argv: list[str], flag: str) -> str:
    return argv[argv.index(flag) + 1]


def make_build_pin() -> dict:
    return {
        "schema_version": 1,
        "build_id": "build-1",
        "app": {
            "name": "Camera Raw",
            "version": "15.4",
            "build": "15.4.0",
        },
        "process_versions": ["15.4"],
        "environment": {
            "operating_system": "test-only OS",
            "gpu": "test-only GPU",
            "color_settings": "sRGB IEC61966-2.1",
            "display_profile": "test-only display profile",
        },
        "license_environment": "test-only license environment",
        "permission_reference": "PERM-TEST-1",
        "counsel_rule_version": "COUNSEL-TEST-1",
        "rea_status_report_sha256": "c" * 64,
        "verification": {
            "method": "test-only fixture verification",
            "verified_utc": "2026-12-15T00:00:00Z",
        },
        "exposed_controls": {
            "formats": ["tiff", "jpeg"],
            "resize": True,
            "max_bit_depth": 16,
        },
    }


def make_rea_snapshot() -> dict:
    return {
        "version": "7.1.0",
        "tool_versions": {
            "rea": "7.1.0",
            "kuna": "1.1000",
            "ghidra": "11.4",
        },
        "status_report_sha256": "c" * 64,
        "session_evidence": "rea-status/test-only.json",
    }


def store_snapshot(store: RestrictedStore) -> tuple[dict[str, bytes], set[str]]:
    files: dict[str, bytes] = {}
    dirs: set[str] = set()
    for path in sorted(store.root.rglob("*")):
        rel = path.relative_to(store.root).as_posix()
        if path.is_dir():
            dirs.add(rel)
        elif path.is_file():
            files[rel] = path.read_bytes()
    return files, dirs


class IsolatedTestCase(unittest.TestCase):
    """Base test case with an isolated temp directory and no real store env."""

    def setUp(self) -> None:
        self._saved_reference_store = os.environ.pop("C41_REFERENCE_STORE", None)
        self.addCleanup(self._restore_reference_store_env)
        self._temp_dir = tempfile.TemporaryDirectory(
            prefix="c41-matrix-test-"
        )
        self.addCleanup(self._temp_dir.cleanup)
        self.tmp = Path(self._temp_dir.name)

    def _restore_reference_store_env(self) -> None:
        if self._saved_reference_store is None:
            os.environ.pop("C41_REFERENCE_STORE", None)
        else:
            os.environ["C41_REFERENCE_STORE"] = self._saved_reference_store

    def make_store(self, name: str = "store") -> RestrictedStore:
        store = RestrictedStore.init(self.tmp / name)
        self.addCleanup(store.close)
        return store


class MatrixFixtureMixin:
    def make_gate_fixture(
        self, store_name: str = "store", gate_name: str = "gate.json"
    ) -> dict:
        store = self.make_store(store_name)
        permission_bytes = b"test-only signed permission record\n"
        counsel_bytes = b"test-only counsel rules version 1\n"
        store.write_bytes("permission.md", permission_bytes)
        store.write_bytes("counsel.md", counsel_bytes)

        build_pin = make_build_pin()
        store.write_json("build-pins/build-1.json", build_pin)
        pin_sha = sha256(store.read_bytes("build-pins/build-1.json"))

        record = gate.create_candidate_gate_record(
            "PERM-TEST-1",
            "COUNSEL-TEST-1",
            {
                "path": str(store.root),
                "access_control": "0700 owner-only test-only store",
            },
            "c" * 64,
            operator="test-only operator",
            created_utc="2026-12-15T00:00:00Z",
            gate_id="gate-test-1",
            permission_record={
                "path": "permission.md",
                "sha256": sha256(permission_bytes),
                "signed": True,
                "permission_reference": "PERM-TEST-1",
            },
            counsel_record={
                "path": "counsel.md",
                "sha256": sha256(counsel_bytes),
                "signed": True,
                "counsel_rule_version": "COUNSEL-TEST-1",
            },
            build_manifests=[
                {
                    "path": "build-pins/build-1.json",
                    "sha256": pin_sha,
                    "build_id": "build-1",
                }
            ],
            approved_reference_set=[
                {"reference_id": "fixture-1", "sha256": "b" * 64}
            ],
        )
        record["status"] = "approved"
        gate.validate_gate_record(record, verify_files=True)

        gate_path = self.tmp / gate_name
        gate_path.write_text(
            strict_json.dumps(record, indent=2) + "\n", encoding="utf-8"
        )
        return {
            "store": store,
            "record": record,
            "gate_path": gate_path,
            "build_pin": build_pin,
            "pin_sha": pin_sha,
        }

    def make_input_file(
        self, name: str = "input.tiff", payload: bytes = b"test-only input tiff"
    ) -> tuple[Path, str]:
        path = self.tmp / name
        path.write_bytes(payload)
        return path, sha256(payload)

    def make_available_row(
        self,
        input_path: Path,
        input_sha: str,
        *,
        row_id: str = "row-1",
        output_filename: str = "render.tiff",
    ) -> dict:
        return {
            "row_id": row_id,
            "cell": "TIFF / sRGB / 16-bit",
            "status": "available",
            "input": {
                "path": str(input_path),
                "manifest_id": "probe-test-1",
                "kind": "synthetic-tiff",
                "sha256": input_sha,
                "width": 16,
                "height": 16,
                "bit_depth": 16,
                "color_space": "sRGB",
            },
            "settings": {
                "process_version": 'crs:ProcessVersion="15.4"',
                "resize": "none",
                "sharpening": {"amount": 0, "radius": 1.0},
            },
            "output_format": "TIFF",
            "color_space": "sRGB",
            "bit_depth": 16,
            "output_filename": output_filename,
            "xmp": "test-only xmp packet",
        }

    def make_unavailable_row(
        self,
        *,
        row_id: str = "row-2",
        evidence_sha256: str | None = None,
        evidence_path: Path | None = None,
    ) -> dict:
        row = {
            "row_id": row_id,
            "cell": "HEIF / P3 / 16-bit",
            "status": "unavailable",
            "reason": "pinned build does not expose HEIF export",
            "check": "build capability probe test-only",
        }
        if evidence_sha256 is not None:
            row["evidence_sha256"] = evidence_sha256
        if evidence_path is not None:
            row["evidence_path"] = str(evidence_path)
        return row

    def make_matrix(self, rows: list[dict], *, build_id: str = "build-1") -> dict:
        return {
            "schema_version": 1,
            "build_id": build_id,
            "rows": rows,
        }

    def make_fake_runner(
        self,
        *,
        payload: bytes = b"test-only rendered output",
        exit_code: int = 0,
        write_output: bool = True,
        empty_output: bool = False,
        extra_file: bool = False,
        observed: list[dict] | None = None,
        return_none: bool = False,
    ):
        def runner(argv: list[str], cwd: str):
            if observed is not None:
                settings_path = Path(option_value(argv, "--settings"))
                row_path = Path(option_value(argv, "--row"))
                output_dir = Path(option_value(argv, "--output-dir"))
                output = Path(option_value(argv, "--output"))
                observed.append(
                    {
                        "argv": list(argv),
                        "cwd": cwd,
                        "cwd_is_dir": Path(cwd).is_dir(),
                        "settings_bytes": settings_path.read_bytes(),
                        "row_bytes": row_path.read_bytes(),
                        "output_dir_is_dir": output_dir.is_dir(),
                        "output_parent_is_output_dir": output.parent
                        == output_dir,
                    }
                )
            output = Path(option_value(argv, "--output"))
            if write_output:
                output.write_bytes(b"" if empty_output else payload)
            if extra_file:
                (output.parent / "extra.bin").write_bytes(b"unexpected")
            if return_none:
                return None
            return SimpleNamespace(
                returncode=exit_code,
                stdout=b"test-only stdout" if exit_code else b"",
                stderr=b"test-only failure" if exit_code else b"",
            )

        return runner

    def run_valid_matrix(self, fixture: dict, **kwargs):
        input_path, input_sha = self.make_input_file()
        evidence_path = self.tmp / "evidence.txt"
        evidence_path.write_bytes(b"test-only missing-cell evidence")
        rows = [
            self.make_available_row(input_path, input_sha),
            self.make_unavailable_row(
                row_id="row-2", evidence_path=evidence_path
            ),
        ]
        matrix_data = self.make_matrix(rows)
        defaults = {
            "gate_path": fixture["gate_path"],
            "store": fixture["store"],
            "snapshot": make_rea_snapshot(),
            "operator": "test-only operator",
            "command_template": list(COMMAND_TEMPLATE),
        }
        defaults.update(kwargs)
        return matrix.run_matrix(matrix_data, **defaults), matrix_data, input_path


class MatrixTests(MatrixFixtureMixin, IsolatedTestCase):
    def test_valid_available_and_unavailable_matrix_writes_manifest_and_coverage(
        self,
    ) -> None:
        fixture = self.make_gate_fixture()
        input_path, input_sha = self.make_input_file()
        evidence_path = self.tmp / "evidence.txt"
        evidence_payload = b"test-only missing-cell evidence"
        evidence_path.write_bytes(evidence_payload)
        direct_evidence_sha = "a" * 64
        available = self.make_available_row(input_path, input_sha)
        unavailable_path = self.make_unavailable_row(
            row_id="row-2", evidence_path=evidence_path
        )
        unavailable_sha = self.make_unavailable_row(
            row_id="row-3", evidence_sha256=direct_evidence_sha
        )
        matrix_data = self.make_matrix(
            [available, unavailable_path, unavailable_sha]
        )
        observed: list[dict] = []
        work_root = self.tmp / "work"
        payload = b"test-only rendered output bytes"

        result = matrix.run_matrix(
            matrix_data,
            gate_path=fixture["gate_path"],
            store=fixture["store"],
            snapshot=make_rea_snapshot(),
            operator="test-only operator",
            command_template=list(COMMAND_TEMPLATE),
            runner=self.make_fake_runner(payload=payload, observed=observed),
            work_root=work_root,
            created_utc="2026-12-15T12:00:00Z",
        )

        self.assertEqual(result["build_id"], "build-1")
        self.assertEqual(len(result["manifests"]), 1)
        self.assertEqual(len(observed), 1)
        self.assertTrue(observed[0]["cwd_is_dir"])
        self.assertTrue(
            Path(observed[0]["cwd"]).resolve().is_relative_to(work_root.resolve())
        )
        argv = observed[0]["argv"]
        self.assertEqual(option_value(argv, "--input"), str(input_path))
        self.assertEqual(option_value(argv, "--row-id"), "row-1")
        self.assertEqual(option_value(argv, "--build-id"), "build-1")
        self.assertEqual(option_value(argv, "--cell"), available["cell"])
        self.assertFalse(any("<" in element for element in argv))
        self.assertTrue(observed[0]["output_dir_is_dir"])
        self.assertTrue(observed[0]["output_parent_is_output_dir"])
        self.assertEqual(
            observed[0]["settings_bytes"],
            strict_json.canonical_bytes(available["settings"]),
        )
        self.assertEqual(
            observed[0]["row_bytes"], strict_json.canonical_bytes(available)
        )

        output_rel = "reference-exports/build-1/row-1/render.tiff"
        manifest_rel = "manifests/build-1/row-1.json"
        coverage_rel = "reference-matrix/build-1/coverage.json"
        self.assertTrue(fixture["store"].exists(output_rel))
        self.assertEqual(fixture["store"].read_bytes(output_rel), payload)
        self.assertEqual(result["output_paths"], {"row-1": output_rel})
        self.assertEqual(result["manifest_paths"], {"row-1": manifest_rel})
        self.assertEqual(
            (fixture["store"].root / output_rel).stat().st_mode & 0o777, 0o600
        )

        stored_manifest = strict_json.load_bytes(
            fixture["store"].read_bytes(manifest_rel)
        )
        manifest.validate_manifest(stored_manifest)
        self.assertEqual(stored_manifest, result["manifests"][0])
        self.assertEqual(stored_manifest["artifact_id"], "build-1/row-1")
        self.assertEqual(stored_manifest["kind"], "reference-export")
        self.assertEqual(stored_manifest["operator"], "test-only operator")
        self.assertEqual(stored_manifest["permission_reference"], "PERM-TEST-1")
        self.assertEqual(stored_manifest["counsel_rule_version"], "COUNSEL-TEST-1")
        self.assertEqual(
            stored_manifest["created_utc"], "2026-12-15T12:00:00Z"
        )
        snapshot = make_rea_snapshot()
        self.assertEqual(
            stored_manifest["rea"],
            {
                "version": snapshot["version"],
                "tool_versions": snapshot["tool_versions"],
                "status_report_sha256": snapshot["status_report_sha256"],
                "session_evidence": snapshot["session_evidence"],
            },
        )
        self.assertEqual(
            stored_manifest["app"],
            {
                "name": "Camera Raw",
                "version": "15.4",
                "build": "15.4.0",
                "build_id": "build-1",
            },
        )
        self.assertEqual(
            stored_manifest["environment"],
            {
                "operating_system": "test-only OS",
                "gpu": "test-only GPU",
                "color_settings": "sRGB IEC61966-2.1",
                "display_profile": "test-only display profile",
                "license_environment": "test-only license environment",
            },
        )
        self.assertEqual(
            stored_manifest["input"],
            {
                "sha256": input_sha,
                "kind": "synthetic-tiff",
                "probe": "probe-test-1",
                "width": 16,
                "height": 16,
                "bit_depth": 16,
                "color_space": "sRGB",
            },
        )
        self.assertEqual(
            stored_manifest["settings"],
            {
                "sha256": strict_json.canonical_sha256(available["settings"]),
                "process_version": 'crs:ProcessVersion="15.4"',
                "export_matrix_row": "row-1",
                "xmp": "test-only xmp packet",
                "driver_command": argv,
            },
        )
        self.assertEqual(
            stored_manifest["outputs"],
            [
                {
                    "sha256": sha256(payload),
                    "format": "TIFF",
                    "color_space": "sRGB",
                    "bit_depth": 16,
                    "byte_length": len(payload),
                    "restricted": True,
                }
            ],
        )
        self.assertEqual(
            stored_manifest["restricted_store"],
            fixture["record"]["restricted_store"],
        )

        stored_coverage = strict_json.load_bytes(
            fixture["store"].read_bytes(coverage_rel)
        )
        self.assertEqual(stored_coverage, result["coverage"])
        schema.validate(
            stored_coverage,
            strict_json.load_path(
                REFERENCE_DIR / "matrix-coverage.schema.json"
            ),
        )
        self.assertEqual(stored_coverage["build_id"], "build-1")
        self.assertEqual(
            stored_coverage["generated_utc"], "2026-12-15T12:00:00Z"
        )
        self.assertEqual(
            stored_coverage["rows"],
            [
                {
                    "row_id": "row-1",
                    "cell": available["cell"],
                    "status": "exported",
                    "manifest_id": manifest_rel,
                    "output_sha256": sha256(payload),
                },
                {
                    "row_id": "row-2",
                    "cell": unavailable_path["cell"],
                    "status": "unavailable",
                    "reason": unavailable_path["reason"],
                    "check": unavailable_path["check"],
                    "evidence_sha256": sha256(evidence_payload),
                },
                {
                    "row_id": "row-3",
                    "cell": unavailable_sha["cell"],
                    "status": "unavailable",
                    "reason": unavailable_sha["reason"],
                    "check": unavailable_sha["check"],
                    "evidence_sha256": direct_evidence_sha,
                },
            ],
        )
        self.assertFalse(fixture["store"].exists("manifests/build-1/row-2.json"))
        self.assertFalse(fixture["store"].exists("manifests/build-1/row-3.json"))

    def test_runner_returning_none_and_mapping_matrix_path(self) -> None:
        fixture = self.make_gate_fixture()
        input_path, input_sha = self.make_input_file()
        matrix_data = self.make_matrix(
            [self.make_available_row(input_path, input_sha)]
        )
        matrix_path = self.tmp / "matrix.json"
        matrix_path.write_text(
            strict_json.dumps(matrix_data, indent=2) + "\n", encoding="utf-8"
        )
        result = matrix.run_matrix(
            matrix_path,
            gate_path=fixture["gate_path"],
            store=fixture["store"],
            snapshot=make_rea_snapshot(),
            operator="test-only operator",
            command_template=list(COMMAND_TEMPLATE),
            runner=self.make_fake_runner(return_none=True),
        )
        self.assertEqual(len(result["manifests"]), 1)
        self.assertTrue(
            fixture["store"].exists(
                "reference-exports/build-1/row-1/render.tiff"
            )
        )

    def test_subprocess_runner_success_and_failure(self) -> None:
        fixture = self.make_gate_fixture()
        input_path, input_sha = self.make_input_file()
        matrix_data = self.make_matrix(
            [self.make_available_row(input_path, input_sha)]
        )
        template = [
            sys.executable,
            "-c",
            "import pathlib, sys; pathlib.Path(sys.argv[1]).write_bytes("
            "b'test-only subprocess output')",
            "<output>",
        ]
        result = matrix.run_matrix(
            matrix_data,
            gate_path=fixture["gate_path"],
            store=fixture["store"],
            snapshot=make_rea_snapshot(),
            operator="test-only operator",
            command_template=template,
        )
        self.assertEqual(len(result["manifests"]), 1)
        self.assertEqual(
            fixture["store"].read_bytes(
                "reference-exports/build-1/row-1/render.tiff"
            ),
            b"test-only subprocess output",
        )

        second = self.make_gate_fixture("store2", "store2-gate.json")
        failing_template = [
            sys.executable,
            "-c",
            "import sys; sys.stderr.write('test-only failure\\n'); sys.exit(7)",
            "<output>",
        ]
        before = store_snapshot(second["store"])
        with self.assertRaises(matrix.MatrixExecutionError):
            matrix.run_matrix(
                matrix_data,
                gate_path=second["gate_path"],
                store=second["store"],
                snapshot=make_rea_snapshot(),
                operator="test-only operator",
                command_template=failing_template,
            )
        self.assertEqual(store_snapshot(second["store"]), before)

    def test_missing_cell_records_and_invalid_unavailable_rows_are_rejected(
        self,
    ) -> None:
        fixture = self.make_gate_fixture()
        input_path, input_sha = self.make_input_file()
        base_row = self.make_available_row(input_path, input_sha)
        evidence_path = self.tmp / "evidence.txt"
        evidence_path.write_bytes(b"test-only evidence")
        unavailable = self.make_unavailable_row(evidence_path=evidence_path)
        before = store_snapshot(fixture["store"])

        variants: list[tuple[str, dict]] = []
        for missing in ("reason", "check"):
            bad = copy.deepcopy(unavailable)
            del bad[missing]
            variants.append((f"missing {missing}", bad))
        no_evidence = copy.deepcopy(unavailable)
        del no_evidence["evidence_path"]
        variants.append(("missing evidence", no_evidence))
        bad_sha = copy.deepcopy(unavailable)
        bad_sha["evidence_sha256"] = "not-a-sha"
        variants.append(("invalid evidence sha", bad_sha))
        mismatch = copy.deepcopy(unavailable)
        mismatch["evidence_sha256"] = "0" * 64
        variants.append(("evidence hash mismatch", mismatch))
        missing_cell = copy.deepcopy(unavailable)
        del missing_cell["cell"]
        variants.append(("missing cell", missing_cell))
        empty_cell = copy.deepcopy(unavailable)
        empty_cell["cell"] = ""
        variants.append(("empty cell", empty_cell))
        output_on_unavailable = copy.deepcopy(unavailable)
        output_on_unavailable["output_format"] = "TIFF"
        variants.append(("unavailable output format", output_on_unavailable))
        bad_input_field = copy.deepcopy(unavailable)
        bad_input_field["input"] = "not-an-object"
        variants.append(("unavailable bad input", bad_input_field))

        for label, bad_row in variants:
            with self.subTest(label=label):
                observed: list[dict] = []
                matrix_data = self.make_matrix([base_row, bad_row])
                with self.assertRaises(matrix.MatrixValidationError):
                    matrix.run_matrix(
                        matrix_data,
                        gate_path=fixture["gate_path"],
                        store=fixture["store"],
                        snapshot=make_rea_snapshot(),
                        operator="test-only operator",
                        command_template=list(COMMAND_TEMPLATE),
                        runner=self.make_fake_runner(observed=observed),
                    )
                self.assertEqual(observed, [])
                self.assertEqual(store_snapshot(fixture["store"]), before)

    def test_strict_invalid_inputs_settings_and_row_ids_are_rejected(self) -> None:
        fixture = self.make_gate_fixture()
        input_path, input_sha = self.make_input_file()
        base_row = self.make_available_row(input_path, input_sha)
        before = store_snapshot(fixture["store"])

        observed: list[dict] = []
        runner = self.make_fake_runner(observed=observed)

        def assert_rejected(label: str, matrix_data, *, use_path: bool = False):
            with self.subTest(label=label):
                target = matrix_data
                if use_path:
                    path = self.tmp / f"matrix-{label.replace(' ', '-')}.json"
                    path.write_text(
                        strict_json.dumps(matrix_data, indent=2) + "\n",
                        encoding="utf-8",
                    )
                    target = path
                with self.assertRaises(matrix.MatrixValidationError):
                    matrix.run_matrix(
                        target,
                        gate_path=fixture["gate_path"],
                        store=fixture["store"],
                        snapshot=make_rea_snapshot(),
                        operator="test-only operator",
                        command_template=list(COMMAND_TEMPLATE),
                        runner=runner,
                    )
                self.assertEqual(observed, [])
                self.assertEqual(store_snapshot(fixture["store"]), before)

        valid_matrix = self.make_matrix([base_row])

        for bad_id in ("/abs", "../x", "a/b", "..", "", "a..b", "has space"):
            bad_row = copy.deepcopy(base_row)
            bad_row["row_id"] = bad_id
            assert_rejected(f"bad row id {bad_id!r}", self.make_matrix([bad_row]))
        assert_rejected(
            "duplicate row id",
            self.make_matrix([base_row, copy.deepcopy(base_row)]),
        )
        for bad_build in ("../build", "/build", "a/b", "..", "bad build"):
            assert_rejected(
                f"bad build id {bad_build!r}",
                self.make_matrix([base_row], build_id=bad_build),
            )

        invalid_rows: list[tuple[str, dict]] = []
        row = copy.deepcopy(base_row)
        del row["input"]
        invalid_rows.append(("missing input", row))
        row = copy.deepcopy(base_row)
        row["input"] = []
        invalid_rows.append(("input not object", row))
        row = copy.deepcopy(base_row)
        row["input"]["path"] = str(self.tmp / "missing-input.tiff")
        invalid_rows.append(("missing input file", row))
        row = copy.deepcopy(base_row)
        row["input"]["kind"] = "raw"
        invalid_rows.append(("invalid input kind", row))
        row = copy.deepcopy(base_row)
        row["input"]["sha256"] = "0" * 64
        invalid_rows.append(("input hash mismatch", row))
        row = copy.deepcopy(base_row)
        row["input"]["sha256"] = "ABC"
        invalid_rows.append(("input hash malformed", row))
        row = copy.deepcopy(base_row)
        row["input"]["width"] = 0
        invalid_rows.append(("zero width", row))
        row = copy.deepcopy(base_row)
        row["input"]["height"] = True
        invalid_rows.append(("bool height", row))
        row = copy.deepcopy(base_row)
        row["input"]["extra"] = "nope"
        invalid_rows.append(("unknown input field", row))
        row = copy.deepcopy(base_row)
        del row["settings"]
        invalid_rows.append(("missing settings", row))
        row = copy.deepcopy(base_row)
        row["settings"] = ["not", "object"]
        invalid_rows.append(("settings not object", row))
        row = copy.deepcopy(base_row)
        del row["settings"]["process_version"]
        invalid_rows.append(("missing process_version", row))
        row = copy.deepcopy(base_row)
        row["settings"]["process_version"] = 15.4
        invalid_rows.append(("non-string process_version", row))
        row = copy.deepcopy(base_row)
        row["settings"]["process_version"] = ""
        invalid_rows.append(("empty process_version", row))
        row = copy.deepcopy(base_row)
        del row["output_format"]
        invalid_rows.append(("missing output format", row))
        row = copy.deepcopy(base_row)
        row["output_format"] = ""
        invalid_rows.append(("empty output format", row))
        row = copy.deepcopy(base_row)
        row["bit_depth"] = 0
        invalid_rows.append(("zero output bit depth", row))
        row = copy.deepcopy(base_row)
        row["bit_depth"] = True
        invalid_rows.append(("bool output bit depth", row))
        row = copy.deepcopy(base_row)
        row["color_space"] = 3
        invalid_rows.append(("non-string output color space", row))
        row = copy.deepcopy(base_row)
        row["xmp"] = 4
        invalid_rows.append(("non-string xmp", row))
        for bad_filename in ("../evil.tiff", "a/b.tiff", "..", ".hidden", ""):
            row = copy.deepcopy(base_row)
            row["output_filename"] = bad_filename
            invalid_rows.append(
                (f"bad output filename {bad_filename!r}", row)
            )
        row = copy.deepcopy(base_row)
        row["reason"] = "not allowed"
        invalid_rows.append(("available row with reason", row))
        row = copy.deepcopy(base_row)
        row["unknown_field"] = "nope"
        invalid_rows.append(("unknown row field", row))

        for label, bad_row in invalid_rows:
            assert_rejected(label, self.make_matrix([bad_row]))

        assert_rejected(
            "empty rows",
            self.make_matrix([]),
        )
        assert_rejected(
            "bad schema version",
            {"schema_version": 2, "build_id": "build-1", "rows": [base_row]},
        )
        assert_rejected(
            "bool schema version",
            {"schema_version": True, "build_id": "build-1", "rows": [base_row]},
        )
        assert_rejected(
            "unknown top field",
            {
                **valid_matrix,
                "unexpected": "nope",
            },
        )
        assert_rejected(
            "nonfinite settings",
            self.make_matrix(
                [
                    {
                        **copy.deepcopy(base_row),
                        "settings": {
                            **copy.deepcopy(base_row["settings"]),
                            "gain": float("nan"),
                        },
                    }
                ]
            ),
        )

        duplicate_path = self.tmp / "duplicate-matrix.json"
        duplicate_path.write_bytes(
            b'{"schema_version": 1, "schema_version": 1, '
            b'"build_id": "build-1", "rows": []}'
        )
        with self.assertRaises(matrix.MatrixValidationError):
            matrix.run_matrix(
                duplicate_path,
                gate_path=fixture["gate_path"],
                store=fixture["store"],
                snapshot=make_rea_snapshot(),
                operator="test-only operator",
                command_template=list(COMMAND_TEMPLATE),
                runner=runner,
            )
        self.assertEqual(store_snapshot(fixture["store"]), before)

    def test_command_template_validation(self) -> None:
        fixture = self.make_gate_fixture()
        input_path, input_sha = self.make_input_file()
        matrix_data = self.make_matrix(
            [self.make_available_row(input_path, input_sha)]
        )
        before = store_snapshot(fixture["store"])
        for label, template in (
            ("empty", []),
            ("string", "fake-driver <output>"),
            ("empty element", ["fake-driver", "", "<output>"]),
            ("no output", ["fake-driver", "<input>"]),
            ("nul", ["fake-driver", "<output>", "a\x00b"]),
        ):
            with self.subTest(label=label):
                with self.assertRaises(matrix.MatrixValidationError):
                    matrix.run_matrix(
                        matrix_data,
                        gate_path=fixture["gate_path"],
                        store=fixture["store"],
                        snapshot=make_rea_snapshot(),
                        operator="test-only operator",
                        command_template=template,
                        runner=self.make_fake_runner(),
                    )
                self.assertEqual(store_snapshot(fixture["store"]), before)

    def test_command_failure_and_output_checks_leave_no_partial_store_writes(
        self,
    ) -> None:
        fixture = self.make_gate_fixture()
        input_path, input_sha = self.make_input_file()
        before = store_snapshot(fixture["store"])

        cases = [
            ("nonzero exit", self.make_fake_runner(exit_code=1)),
            ("no output", self.make_fake_runner(write_output=False)),
            ("empty output", self.make_fake_runner(empty_output=True)),
            ("extra output", self.make_fake_runner(extra_file=True)),
        ]
        for label, runner in cases:
            with self.subTest(label=label):
                matrix_data = self.make_matrix(
                    [self.make_available_row(input_path, input_sha)]
                )
                with self.assertRaises(matrix.MatrixExecutionError):
                    matrix.run_matrix(
                        matrix_data,
                        gate_path=fixture["gate_path"],
                        store=fixture["store"],
                        snapshot=make_rea_snapshot(),
                        operator="test-only operator",
                        command_template=list(COMMAND_TEMPLATE),
                        runner=runner,
                    )
                self.assertEqual(store_snapshot(fixture["store"]), before)

        second_row = self.make_available_row(
            input_path,
            input_sha,
            row_id="row-2",
            output_filename="render-2.tiff",
        )
        matrix_data = self.make_matrix(
            [self.make_available_row(input_path, input_sha), second_row]
        )

        def failing_second(argv: list[str], cwd: str):
            if option_value(argv, "--row-id") == "row-2":
                return SimpleNamespace(returncode=3, stdout=b"", stderr=b"boom")
            output = Path(option_value(argv, "--output"))
            output.write_bytes(b"test-only first row output")
            return SimpleNamespace(returncode=0, stdout=b"", stderr=b"")

        with self.assertRaises(matrix.MatrixExecutionError):
            matrix.run_matrix(
                matrix_data,
                gate_path=fixture["gate_path"],
                store=fixture["store"],
                snapshot=make_rea_snapshot(),
                operator="test-only operator",
                command_template=list(COMMAND_TEMPLATE),
                runner=failing_second,
            )
        self.assertEqual(store_snapshot(fixture["store"]), before)
        self.assertFalse(
            fixture["store"].exists("reference-matrix/build-1/coverage.json")
        )

    def test_existing_files_are_not_overwritten(self) -> None:
        fixture = self.make_gate_fixture()
        observed: list[dict] = []
        matrix_data = self.make_matrix(
            [
                self.make_available_row(
                    *self.make_input_file()
                )
            ]
        )
        matrix.run_matrix(
            matrix_data,
            gate_path=fixture["gate_path"],
            store=fixture["store"],
            snapshot=make_rea_snapshot(),
            operator="test-only operator",
            command_template=list(COMMAND_TEMPLATE),
            runner=self.make_fake_runner(
                payload=b"first run output", observed=observed
            ),
        )
        before = store_snapshot(fixture["store"])
        self.assertEqual(len(observed), 1)
        rerun_observed: list[dict] = []
        with self.assertRaises(FileExistsError):
            matrix.run_matrix(
                matrix_data,
                gate_path=fixture["gate_path"],
                store=fixture["store"],
                snapshot=make_rea_snapshot(),
                operator="test-only operator",
                command_template=list(COMMAND_TEMPLATE),
                runner=self.make_fake_runner(
                    payload=b"second run output", observed=rerun_observed
                ),
            )
        self.assertEqual(rerun_observed, [])
        self.assertEqual(store_snapshot(fixture["store"]), before)
        self.assertEqual(
            fixture["store"].read_bytes(
                "reference-exports/build-1/row-1/render.tiff"
            ),
            b"first run output",
        )

    def test_candidate_gate_fails_without_store_writes_or_execution(self) -> None:
        fixture = self.make_gate_fixture()
        input_path, input_sha = self.make_input_file()
        matrix_data = self.make_matrix(
            [self.make_available_row(input_path, input_sha)]
        )
        candidate = gate.create_candidate_gate_record(
            "PERM-TEST-1",
            "COUNSEL-TEST-1",
            fixture["record"]["restricted_store"],
            "c" * 64,
            operator="test-only operator",
        )
        candidate_path = self.tmp / "candidate-gate.json"
        candidate_path.write_text(
            strict_json.dumps(candidate, indent=2) + "\n", encoding="utf-8"
        )
        before = store_snapshot(fixture["store"])
        observed: list[dict] = []
        work_root = self.tmp / "candidate-work"
        with self.assertRaises(gate.GateNotApprovedError):
            matrix.run_matrix(
                matrix_data,
                gate_path=candidate_path,
                store=fixture["store"],
                snapshot=make_rea_snapshot(),
                operator="test-only operator",
                command_template=list(COMMAND_TEMPLATE),
                runner=self.make_fake_runner(observed=observed),
                work_root=work_root,
            )
        self.assertEqual(observed, [])
        self.assertEqual(store_snapshot(fixture["store"]), before)
        self.assertFalse(work_root.exists())

    def test_build_id_pin_alignment_and_store_match_are_enforced(self) -> None:
        fixture = self.make_gate_fixture()
        input_path, input_sha = self.make_input_file()
        row = self.make_available_row(input_path, input_sha)
        before = store_snapshot(fixture["store"])
        observed: list[dict] = []

        with self.assertRaises(matrix.MatrixError):
            matrix.run_matrix(
                self.make_matrix([row], build_id="build-missing"),
                gate_path=fixture["gate_path"],
                store=fixture["store"],
                snapshot=make_rea_snapshot(),
                operator="test-only operator",
                command_template=list(COMMAND_TEMPLATE),
                runner=self.make_fake_runner(observed=observed),
            )
        self.assertEqual(observed, [])
        self.assertEqual(store_snapshot(fixture["store"]), before)

        second_store = self.make_store("store-other")
        before_second = store_snapshot(second_store)
        with self.assertRaises(matrix.MatrixError):
            matrix.run_matrix(
                self.make_matrix([row]),
                gate_path=fixture["gate_path"],
                store=second_store,
                snapshot=make_rea_snapshot(),
                operator="test-only operator",
                command_template=list(COMMAND_TEMPLATE),
                runner=self.make_fake_runner(observed=observed),
            )
        self.assertEqual(observed, [])
        self.assertEqual(store_snapshot(second_store), before_second)

        misaligned_pin = make_build_pin()
        misaligned_pin["permission_reference"] = "PERM-OTHER"
        fixture["store"].write_json(
            "build-pins/build-misaligned.json", misaligned_pin
        )
        misaligned_sha = sha256(
            fixture["store"].read_bytes("build-pins/build-misaligned.json")
        )
        misaligned_record = copy.deepcopy(fixture["record"])
        misaligned_record["build_manifests"] = [
            {
                "path": "build-pins/build-misaligned.json",
                "sha256": misaligned_sha,
                "build_id": "build-1",
            }
        ]
        gate.validate_gate_record(misaligned_record, verify_files=True)
        misaligned_gate_path = self.tmp / "misaligned-gate.json"
        misaligned_gate_path.write_text(
            strict_json.dumps(misaligned_record, indent=2) + "\n",
            encoding="utf-8",
        )
        before_misaligned = store_snapshot(fixture["store"])
        with self.assertRaises(matrix.MatrixError):
            matrix.run_matrix(
                self.make_matrix([row]),
                gate_path=misaligned_gate_path,
                store=fixture["store"],
                snapshot=make_rea_snapshot(),
                operator="test-only operator",
                command_template=list(COMMAND_TEMPLATE),
                runner=self.make_fake_runner(observed=observed),
            )
        self.assertEqual(observed, [])
        self.assertEqual(store_snapshot(fixture["store"]), before_misaligned)

    def test_tampered_gate_is_refused_without_writes(self) -> None:
        fixture = self.make_gate_fixture()
        input_path, input_sha = self.make_input_file()
        matrix_data = self.make_matrix(
            [self.make_available_row(input_path, input_sha)]
        )
        (fixture["store"].root / "permission.md").write_bytes(
            b"tampered permission record"
        )
        before = store_snapshot(fixture["store"])
        observed: list[dict] = []
        with self.assertRaises(gate.GateValidationError):
            matrix.run_matrix(
                matrix_data,
                gate_path=fixture["gate_path"],
                store=fixture["store"],
                snapshot=make_rea_snapshot(),
                operator="test-only operator",
                command_template=list(COMMAND_TEMPLATE),
                runner=self.make_fake_runner(observed=observed),
            )
        self.assertEqual(observed, [])
        self.assertEqual(store_snapshot(fixture["store"]), before)


if __name__ == "__main__":
    unittest.main()
