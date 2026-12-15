"""Isolated tests for the Phase 0 reference harness core."""

from __future__ import annotations

import hashlib
import os
import shutil
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

REFERENCE_DIR = Path(__file__).resolve().parents[2]
if str(REFERENCE_DIR) not in sys.path:
    sys.path.insert(0, str(REFERENCE_DIR))

from harness import gate, manifest, rea, schema, strict_json  # noqa: E402
from harness.store import RestrictedStore, RestrictedStoreError  # noqa: E402


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


class IsolatedTestCase(unittest.TestCase):
    """Base test case with an isolated temp directory and no real store env."""

    def setUp(self) -> None:
        self._saved_reference_store = os.environ.pop("C41_REFERENCE_STORE", None)
        self.addCleanup(self._restore_reference_store_env)
        self._temp_dir = tempfile.mkdtemp(prefix="c41-ref-harness-test-")
        self.tmp = Path(self._temp_dir)
        self.addCleanup(shutil.rmtree, self._temp_dir, True)

    def _restore_reference_store_env(self) -> None:
        if self._saved_reference_store is None:
            os.environ.pop("C41_REFERENCE_STORE", None)
        else:
            os.environ["C41_REFERENCE_STORE"] = self._saved_reference_store

    def make_store(self, name: str = "store") -> RestrictedStore:
        store = RestrictedStore.init(self.tmp / name)
        self.addCleanup(store.close)
        return store


class StrictJSONTests(IsolatedTestCase):
    def test_rejects_duplicate_keys_at_any_depth(self) -> None:
        with self.assertRaises(strict_json.StrictJSONError):
            strict_json.loads('{"a": 1, "a": 2}')
        with self.assertRaises(strict_json.StrictJSONError):
            strict_json.loads('{"outer": {"x": 1, "x": 2}}')
        with self.assertRaises(strict_json.StrictJSONError):
            strict_json.load_bytes(b'{"a":1,"a":2}')

    def test_rejects_non_finite_numbers_and_overflow(self) -> None:
        for text in ("NaN", "Infinity", "-Infinity", '{"x": NaN}', '{"x": 1e999}'):
            with self.assertRaises(strict_json.StrictJSONError):
                strict_json.loads(text)
        with self.assertRaises(strict_json.StrictJSONError):
            strict_json.dumps({"x": float("nan")})
        with self.assertRaises(strict_json.StrictJSONError):
            strict_json.dumps({"x": float("inf")})
        with self.assertRaises(strict_json.StrictJSONError):
            strict_json.validate_json_value({"x": float("-inf")})

    def test_rejects_invalid_json_invalid_utf8_and_bad_types(self) -> None:
        with self.assertRaises(strict_json.StrictJSONError):
            strict_json.loads("{not json")
        with self.assertRaises(strict_json.StrictJSONError):
            strict_json.load_bytes(b"\xff\xfe\xfd")
        with self.assertRaises(strict_json.StrictJSONError):
            strict_json.dumps({"tuple": (1, 2)})
        with self.assertRaises(strict_json.StrictJSONError):
            strict_json.dumps({1: "bad-key"})
        with self.assertRaises(strict_json.StrictJSONError):
            strict_json.dumps("\ud800")

    def test_load_path_and_canonical_hash(self) -> None:
        path = self.tmp / "value.json"
        raw = '{"a": 2, "b": 1}\n'.encode("utf-8")
        path.write_bytes(raw)
        self.assertEqual(strict_json.load_path(path), {"a": 2, "b": 1})
        self.assertEqual(strict_json.canonical_dumps({"b": 1, "a": 2}), '{"a":2,"b":1}')
        self.assertEqual(
            strict_json.canonical_sha256({"b": 1, "a": 2}),
            sha256(b'{"a":2,"b":1}'),
        )
        self.assertEqual(strict_json.sha256_bytes(raw), sha256(raw))


class SchemaTests(IsolatedTestCase):
    def test_supports_defs_ref_types_and_constraints(self) -> None:
        test_schema = {
            "type": "object",
            "additionalProperties": False,
            "required": ["id", "kind", "items"],
            "properties": {
                "id": {"$ref": "#/$defs/hash"},
                "kind": {"type": "string", "enum": ["a", "b"]},
                "items": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": 2,
                    "uniqueItems": True,
                    "items": {"type": "integer", "minimum": 1, "maximum": 9},
                },
                "created": {"type": "string", "format": "date-time"},
            },
            "$defs": {"hash": {"type": "string", "pattern": "^[0-9a-f]{8}$"}},
        }
        schema.validate(
            {
                "id": "deadbeef",
                "kind": "a",
                "items": [1, 2],
                "created": "2026-12-15T12:34:56.5+02:00",
            },
            test_schema,
        )
        with self.assertRaises(schema.SchemaValidationError) as missing:
            schema.validate(
                {"kind": "a", "items": [1]},
                test_schema,
            )
        self.assertIn("$.id", str(missing.exception))
        with self.assertRaises(schema.SchemaValidationError) as extra:
            schema.validate(
                {"id": "deadbeef", "kind": "a", "items": [1], "extra": True},
                test_schema,
            )
        self.assertIn("$.extra", str(extra.exception))
        with self.assertRaises(schema.SchemaValidationError):
            schema.validate({"id": "deadbeef", "kind": "a", "items": [1, 1]}, test_schema)
        with self.assertRaises(schema.SchemaValidationError):
            schema.validate({"id": "deadbeef", "kind": "a", "items": [0]}, test_schema)

    def test_bool_is_not_integer_or_number_and_equality_is_json_safe(self) -> None:
        int_schema = {"type": "integer"}
        number_schema = {"type": "number"}
        with self.assertRaises(schema.SchemaValidationError):
            schema.validate(True, int_schema)
        with self.assertRaises(schema.SchemaValidationError):
            schema.validate(False, number_schema)
        schema.validate(1, int_schema)
        schema.validate(1.0, int_schema)
        with self.assertRaises(schema.SchemaValidationError):
            schema.validate(1.5, int_schema)
        with self.assertRaises(schema.SchemaValidationError):
            schema.validate(True, {"const": 1})
        with self.assertRaises(schema.SchemaValidationError):
            schema.validate(1, {"enum": [True]})
        schema.validate(True, {"enum": [True]})

    def test_pattern_does_not_match_trailing_newline(self) -> None:
        pattern_schema = {"type": "string", "pattern": "^[0-9a-f]{4}$"}
        schema.validate("abcd", pattern_schema)
        with self.assertRaises(schema.SchemaValidationError):
            schema.validate("abcd\n", pattern_schema)

    def test_date_time_validation(self) -> None:
        dt_schema = {"type": "string", "format": "date-time"}
        for value in (
            "2026-12-15T12:34:56Z",
            "2026-12-15t12:34:56z",
            "2024-02-29T00:00:00.123-05:30",
            "2026-12-15T23:59:60+00:00",
        ):
            schema.validate(value, dt_schema)
        for value in (
            "2026-12-15",
            "2026-12-15 12:34:56Z",
            "2026-02-29T12:00:00Z",
            "2026-12-15T24:00:00Z",
            "2026-12-15T12:60:00Z",
            "2026-12-15T12:34:56",
            "2026-12-15T12:34:56+24:00",
        ):
            with self.assertRaises(schema.SchemaValidationError, msg=value):
                schema.validate(value, dt_schema)

    def test_oneof_anyof_and_unsupported_schema_failures(self) -> None:
        one_of = {
            "oneOf": [
                {"type": "string", "minLength": 1},
                {"type": "integer", "minimum": 1},
            ]
        }
        schema.validate("x", one_of)
        schema.validate(2, one_of)
        with self.assertRaises(schema.SchemaValidationError):
            schema.validate(None, one_of)
        with self.assertRaises(schema.SchemaValidationError):
            schema.validate(2, {"oneOf": [{"type": "integer"}, {"type": "number"}]})
        schema.validate(2, {"anyOf": [{"type": "string"}, {"type": "integer"}]})
        with self.assertRaises(schema.SchemaValidationError):
            schema.validate(2, {"anyOf": [{"type": "string"}, {"type": "boolean"}]})

        with self.assertRaises(schema.SchemaDefinitionError):
            schema.validate({}, {"type": "object", "patternProperties": {}})
        with self.assertRaises(schema.SchemaDefinitionError):
            schema.validate("x", {"type": "string", "format": "email"})
        with self.assertRaises(schema.SchemaDefinitionError):
            schema.validate("x", {"type": "string", "pattern": "["})
        with self.assertRaises(schema.SchemaDefinitionError):
            schema.validate(1, {"$ref": "https://example.com/schema.json"})
        with self.assertRaises(schema.SchemaDefinitionError):
            schema.validate(1, {"$ref": "#/$defs/missing", "$defs": {}})
        cyclic = {"$defs": {"loop": {"$ref": "#/$defs/loop"}}, "$ref": "#/$defs/loop"}
        with self.assertRaises(schema.SchemaDefinitionError):
            schema.validate(1, cyclic)

    def test_matrix_and_build_pin_schemas_validate_fixtures(self) -> None:
        build_pin_schema = strict_json.load_path(
            REFERENCE_DIR / "build-pin.schema.json"
        )
        matrix_schema = strict_json.load_path(
            REFERENCE_DIR / "matrix-coverage.schema.json"
        )
        build_pin = self.make_build_pin()
        schema.validate(build_pin, build_pin_schema)
        matrix = {
            "schema_version": 1,
            "build_id": "build-1",
            "generated_utc": "2026-12-15T00:00:00Z",
            "rows": [
                {
                    "row_id": "row-1",
                    "cell": "tiff/srgb/16",
                    "status": "exported",
                    "manifest_id": "manifest-1",
                    "output_sha256": "a" * 64,
                },
                {
                    "row_id": "row-2",
                    "cell": "heif/p3/16",
                    "status": "unavailable",
                    "reason": "build does not expose HEIF export",
                    "check": "build capability probe test-only",
                    "evidence_sha256": "b" * 64,
                },
            ],
        }
        schema.validate(matrix, matrix_schema)
        bad_unavailable = {
            **matrix,
            "rows": [
                {
                    "row_id": "row-2",
                    "cell": "heif/p3/16",
                    "status": "unavailable",
                    "reason": "missing check",
                }
            ],
        }
        with self.assertRaises(schema.SchemaValidationError):
            schema.validate(bad_unavailable, matrix_schema)
        bad_exported = {
            **matrix,
            "rows": [
                {
                    "row_id": "row-1",
                    "cell": "tiff/srgb/16",
                    "status": "exported",
                    "manifest_id": "manifest-1",
                }
            ],
        }
        with self.assertRaises(schema.SchemaValidationError):
            schema.validate(bad_exported, matrix_schema)

    @staticmethod
    def make_build_pin() -> dict:
        return {
            "schema_version": 1,
            "build_id": "build-1",
            "app": {"name": "Camera Raw", "version": "15.4", "build": "15.4.0"},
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


class StoreTests(IsolatedTestCase):
    def test_write_read_modes_json_and_exclusive_creation(self) -> None:
        store = self.make_store()
        self.assertTrue(store.exists("missing.bin") is False)
        self.assertFalse(store.exists("nested/missing.bin"))

        store.write_bytes("captures/raw.bin", b"test-only restricted bytes")
        path = store.root / "captures" / "raw.bin"
        self.assertEqual(store.read_bytes("captures/raw.bin"), b"test-only restricted bytes")
        self.assertEqual(path.stat().st_mode & 0o777, 0o600)
        self.assertEqual((store.root / "captures").stat().st_mode & 0o777, 0o700)
        self.assertEqual(store.root.stat().st_mode & 0o777, 0o700)
        self.assertTrue(store.exists("captures/raw.bin"))

        with self.assertRaises(FileExistsError):
            store.write_bytes("captures/raw.bin", b"replacement")
        self.assertEqual(store.read_bytes("captures/raw.bin"), b"test-only restricted bytes")

        store.write_json("manifests/m.json", {"b": 2, "a": [1, True]})
        loaded = strict_json.load_bytes(store.read_bytes("manifests/m.json"))
        self.assertEqual(loaded, {"b": 2, "a": [1, True]})
        self.assertEqual((store.root / "manifests" / "m.json").stat().st_mode & 0o777, 0o600)

        with self.assertRaises(strict_json.StrictJSONError):
            store.write_json("manifests/bad.json", {"x": float("nan")})
        self.assertFalse(store.exists("manifests/bad.json"))

        store.ensure_dirs("a/b", "c")
        self.assertTrue((store.root / "a" / "b").is_dir())
        self.assertEqual((store.root / "a" / "b").stat().st_mode & 0o777, 0o700)
        self.assertTrue((store.root / "c").is_dir())

    def test_store_file_hashes_and_does_not_overwrite(self) -> None:
        store = self.make_store()
        source = self.tmp / "source.bin"
        payload = b"test-only source payload" * 100
        source.write_bytes(payload)
        result = store.store_file("outputs/render.bin", source)
        self.assertEqual(result["sha256"], sha256(payload))
        self.assertEqual(result["byte_length"], len(payload))
        self.assertEqual(store.read_bytes("outputs/render.bin"), payload)
        with self.assertRaises(FileExistsError):
            store.store_file("outputs/render.bin", source)
        self.assertEqual(store.read_bytes("outputs/render.bin"), payload)

        link = self.tmp / "source-link.bin"
        os.symlink(source, link)
        with self.assertRaises(RestrictedStoreError):
            store.store_file("outputs/link.bin", link)
        self.assertFalse(store.exists("outputs/link.bin"))

    def test_rejects_bad_relative_paths(self) -> None:
        store = self.make_store()
        for rel in (
            "",
            "/etc/passwd",
            "../outside",
            "a/../outside",
            ".",
            "./a",
            "a/./b",
            "a//b",
            "a/",
            "a\x00b",
        ):
            with self.assertRaises(RestrictedStoreError, msg=repr(rel)):
                store.write_bytes(rel, b"x")
            with self.assertRaises(RestrictedStoreError, msg=repr(rel)):
                store.read_bytes(rel)
            with self.assertRaises(RestrictedStoreError, msg=repr(rel)):
                store.exists(rel)

    def test_rejects_symlinks_in_child_paths(self) -> None:
        store = self.make_store()
        outside_file = self.tmp / "outside.txt"
        outside_file.write_bytes(b"outside")
        outside_dir = self.tmp / "outside-dir"
        outside_dir.mkdir(mode=0o700)
        os.symlink(outside_file, store.root / "link-file")
        os.symlink(outside_dir, store.root / "link-dir")

        with self.assertRaises(RestrictedStoreError):
            store.read_bytes("link-file")
        with self.assertRaises(RestrictedStoreError):
            store.exists("link-file")
        with self.assertRaises((FileExistsError, RestrictedStoreError)):
            store.write_bytes("link-file", b"x")
        with self.assertRaises(RestrictedStoreError):
            store.write_bytes("link-dir/new.bin", b"x")
        with self.assertRaises(RestrictedStoreError):
            store.read_bytes("link-dir/whatever")
        with self.assertRaises(RestrictedStoreError):
            store.exists("link-dir")
        with self.assertRaises(RestrictedStoreError):
            store.ensure_dirs("link-dir/nested")

    def test_rejects_repository_paths_and_insecure_roots(self) -> None:
        repo = self.tmp / "repo"
        repo.mkdir(mode=0o700)
        for candidate in (repo, repo / "store"):
            with self.assertRaises(RestrictedStoreError):
                RestrictedStore.init(candidate, repo_root=repo)
        with self.assertRaises(RestrictedStoreError):
            RestrictedStore.init(self.tmp, repo_root=repo)

        outside = RestrictedStore.init(self.tmp / "outside", repo_root=repo)
        self.addCleanup(outside.close)
        self.assertTrue(outside.root.is_dir())

        real_root = self.tmp / "real-root"
        real_root.mkdir(mode=0o700)
        link_root = self.tmp / "link-root"
        os.symlink(real_root, link_root)
        with self.assertRaises(RestrictedStoreError):
            RestrictedStore.init(link_root, repo_root=repo)

        loose_root = self.tmp / "loose-root"
        loose_root.mkdir(mode=0o700)
        os.chmod(loose_root, 0o755)
        with self.assertRaises(RestrictedStoreError):
            RestrictedStore.init(loose_root, repo_root=repo)


class FixtureMixin:
    def make_gate_fixture(self) -> dict:
        store = self.make_store("store")
        permission_bytes = b"test-only signed permission record\n"
        counsel_bytes = b"test-only counsel rules version 1\n"
        permission_hash = sha256(permission_bytes)
        counsel_hash = sha256(counsel_bytes)
        store.write_bytes("permission.md", permission_bytes)
        store.write_bytes("counsel.md", counsel_bytes)

        build_pin = SchemaTests.make_build_pin()
        store.write_json("build-pins/build-1.json", build_pin)
        pin_sha = sha256(store.read_bytes("build-pins/build-1.json"))
        approved_refs = [{"reference_id": "fixture-1", "sha256": "b" * 64}]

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
                "sha256": permission_hash,
                "signed": True,
                "permission_reference": "PERM-TEST-1",
            },
            counsel_record={
                "path": "counsel.md",
                "sha256": counsel_hash,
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
            approved_reference_set=approved_refs,
        )
        record["status"] = "approved"
        gate.validate_gate_record(record, verify_files=True)

        gate_path = self.tmp / "gate.json"
        gate_path.write_text(
            strict_json.dumps(record, indent=2) + "\n", encoding="utf-8"
        )
        return {
            "store": store,
            "record": record,
            "gate_path": gate_path,
            "build_pin": build_pin,
            "permission_hash": permission_hash,
            "counsel_hash": counsel_hash,
            "pin_sha": pin_sha,
        }

    def make_rea_snapshot(self) -> dict:
        raw = make_raw_status_report()
        return rea.snapshot_from_status_report(
            raw,
            "7.1.0",
            {
                "opencode_config": {"test-only-config": {"sha256": "d" * 64}},
                "rea_skills": {"reverse-engineer-anything/SKILL.md": {"sha256": "e" * 64}},
            },
        )


def make_status_report_dict() -> dict:
    return {
        "ok": True,
        "exit_code": 0,
        "checks": [
            {"name": "rea", "status": "ok", "version": "7.1.0", "detail": "ready"},
            {"name": "kuna", "status": "ok", "version": "1.1000"},
            {
                "name": "ghidra",
                "status": "ok",
                "version": "11.4",
                "secret_token": "must-not-leak",
            },
        ],
    }


def make_raw_status_report() -> bytes:
    return strict_json.dumps(make_status_report_dict(), indent=2).encode("utf-8")


class GateTests(FixtureMixin, IsolatedTestCase):
    def test_candidate_record_is_never_approved(self) -> None:
        store = self.make_store()
        candidate = gate.create_candidate_gate_record(
            "PERM-TEST-1",
            "COUNSEL-TEST-1",
            {"path": str(store.root), "access_control": "0700 owner-only test-only"},
            "c" * 64,
            operator="test-only operator",
        )
        self.assertEqual(candidate["status"], "candidate")
        self.assertEqual(candidate["build_manifests"], [])
        self.assertNotIn("permission_record", candidate)
        gate.validate_gate_record(candidate, verify_files=True)
        candidate_path = self.tmp / "candidate-gate.json"
        candidate_path.write_text(strict_json.dumps(candidate), encoding="utf-8")
        with self.assertRaises(gate.GateNotApprovedError):
            gate.require_approved_gate(candidate_path)

    def test_valid_approved_gate_record(self) -> None:
        fixture = self.make_gate_fixture()
        record = gate.validate_gate_record(fixture["gate_path"], verify_files=True)
        self.assertEqual(record["status"], "approved")
        self.assertEqual(
            gate.require_approved_gate(fixture["gate_path"])["gate_id"], "gate-test-1"
        )
        self.assertEqual(gate.validate_build_pin(fixture["build_pin"])["build_id"], "build-1")

    def test_waived_gate_requires_direction_and_valid_build_pins(self) -> None:
        fixture = self.make_gate_fixture()
        base = fixture["record"]
        waived = strict_json.loads(strict_json.dumps(base))
        waived["status"] = "waived"
        waived.pop("permission_record")
        waived.pop("counsel_record")
        waived["approved_reference_set"] = []
        waived["user_directed_waiver"] = {
            "directed_by": "test-only user",
            "directive": "ignore the permission record for this reference run",
            "recorded_utc": "2026-12-15T00:00:00Z",
            "permission_record_status": "ignored-by-user-direction",
        }
        waived_path = self.tmp / "waived-gate.json"
        waived_path.write_text(strict_json.dumps(waived), encoding="utf-8")
        self.assertEqual(
            gate.require_approved_gate(waived_path)["status"], "waived"
        )

        missing_waiver = strict_json.loads(strict_json.dumps(waived))
        del missing_waiver["user_directed_waiver"]
        with self.assertRaises(gate.GateValidationError):
            gate.validate_gate_record(missing_waiver, verify_files=True)

        empty_builds = strict_json.loads(strict_json.dumps(waived))
        empty_builds["build_manifests"] = []
        with self.assertRaises(gate.GateValidationError):
            gate.validate_gate_record(empty_builds, verify_files=True)

        tampered_pin = strict_json.loads(strict_json.dumps(waived))
        tampered_pin["build_manifests"][0]["sha256"] = "0" * 64
        with self.assertRaises(gate.GateValidationError):
            gate.validate_gate_record(tampered_pin, verify_files=True)

        candidate_path = self.tmp / "candidate-waived.json"
        candidate = strict_json.loads(strict_json.dumps(waived))
        candidate["status"] = "candidate"
        candidate_path.write_text(strict_json.dumps(candidate), encoding="utf-8")
        with self.assertRaises(gate.GateNotApprovedError):
            gate.require_approved_gate(candidate_path)

    def test_approved_gate_rejects_missing_records_and_unsigned_records(self) -> None:
        fixture = self.make_gate_fixture()
        base = fixture["record"]

        mutations = []
        missing_permission = strict_json.loads(strict_json.dumps(base))
        del missing_permission["permission_record"]
        mutations.append(missing_permission)

        missing_counsel = strict_json.loads(strict_json.dumps(base))
        del missing_counsel["counsel_record"]
        mutations.append(missing_counsel)

        unsigned_permission = strict_json.loads(strict_json.dumps(base))
        unsigned_permission["permission_record"]["signed"] = False
        mutations.append(unsigned_permission)

        unsigned_counsel = strict_json.loads(strict_json.dumps(base))
        unsigned_counsel["counsel_record"]["signed"] = False
        mutations.append(unsigned_counsel)

        bad_permission_ref = strict_json.loads(strict_json.dumps(base))
        bad_permission_ref["permission_record"]["permission_reference"] = "OTHER"
        mutations.append(bad_permission_ref)

        bad_counsel_version = strict_json.loads(strict_json.dumps(base))
        bad_counsel_version["counsel_record"]["counsel_rule_version"] = "OTHER"
        mutations.append(bad_counsel_version)

        for mutated in mutations:
            with self.assertRaises(gate.GateValidationError):
                gate.validate_gate_record(mutated, verify_files=True)

    def test_approved_gate_rejects_empty_lists_and_bad_hashes_or_pins(self) -> None:
        fixture = self.make_gate_fixture()
        base = fixture["record"]

        empty_builds = strict_json.loads(strict_json.dumps(base))
        empty_builds["build_manifests"] = []
        with self.assertRaises(gate.GateValidationError):
            gate.validate_gate_record(empty_builds, verify_files=True)

        empty_refs = strict_json.loads(strict_json.dumps(base))
        empty_refs["approved_reference_set"] = []
        with self.assertRaises(gate.GateValidationError):
            gate.validate_gate_record(empty_refs, verify_files=True)

        bad_permission_hash = strict_json.loads(strict_json.dumps(base))
        bad_permission_hash["permission_record"]["sha256"] = "0" * 64
        with self.assertRaises(gate.GateValidationError):
            gate.validate_gate_record(bad_permission_hash, verify_files=True)

        bad_counsel_hash = strict_json.loads(strict_json.dumps(base))
        bad_counsel_hash["counsel_record"]["sha256"] = "0" * 64
        with self.assertRaises(gate.GateValidationError):
            gate.validate_gate_record(bad_counsel_hash, verify_files=True)

        bad_pin_hash = strict_json.loads(strict_json.dumps(base))
        bad_pin_hash["build_manifests"][0]["sha256"] = "0" * 64
        with self.assertRaises(gate.GateValidationError):
            gate.validate_gate_record(bad_pin_hash, verify_files=True)

        bad_build_id = strict_json.loads(strict_json.dumps(base))
        bad_build_id["build_manifests"][0]["build_id"] = "other-build"
        with self.assertRaises(gate.GateValidationError):
            gate.validate_gate_record(bad_build_id, verify_files=True)

        store = fixture["store"]
        malformed_bytes = b'{"schema_version": 1, "bad": }'
        store.write_bytes("build-pins/malformed.json", malformed_bytes)
        malformed = strict_json.loads(strict_json.dumps(base))
        malformed["build_manifests"] = [
            {
                "path": "build-pins/malformed.json",
                "sha256": sha256(malformed_bytes),
            }
        ]
        with self.assertRaises(gate.GateValidationError):
            gate.validate_gate_record(malformed, verify_files=True)

        invalid_pin = {"schema_version": 1, "build_id": "bad"}
        store.write_json("build-pins/invalid.json", invalid_pin)
        invalid_pin_ref = strict_json.loads(strict_json.dumps(base))
        invalid_pin_ref["build_manifests"] = [
            {
                "path": "build-pins/invalid.json",
                "sha256": sha256(store.read_bytes("build-pins/invalid.json")),
            }
        ]
        with self.assertRaises(gate.GateValidationError):
            gate.validate_gate_record(invalid_pin_ref, verify_files=True)

        traversal = strict_json.loads(strict_json.dumps(base))
        traversal["permission_record"]["path"] = "../outside.md"
        with self.assertRaises(gate.GateValidationError):
            gate.validate_gate_record(traversal, verify_files=True)

        repo_store = strict_json.loads(strict_json.dumps(base))
        repo_store["restricted_store"]["path"] = str(Path(__file__).resolve().parents[3])
        with self.assertRaises(gate.GateValidationError):
            gate.validate_gate_record(repo_store, verify_files=True)

    def test_strict_json_is_required_for_gate_files(self) -> None:
        fixture = self.make_gate_fixture()
        duplicate_gate = self.tmp / "duplicate-gate.json"
        duplicate_gate.write_bytes(
            b'{"schema_version": 1, "status": "candidate", "status": "approved"}'
        )
        with self.assertRaises(strict_json.StrictJSONError):
            gate.validate_gate_record(duplicate_gate)

    def test_build_pin_validation_requires_license_environment(self) -> None:
        fixture = self.make_gate_fixture()
        valid = fixture["build_pin"]
        self.assertEqual(gate.validate_build_pin(valid)["license_environment"], "test-only license environment")
        missing = strict_json.loads(strict_json.dumps(valid))
        del missing["license_environment"]
        with self.assertRaises(schema.SchemaValidationError):
            gate.validate_build_pin(missing)


class ReaTests(IsolatedTestCase):
    def test_snapshot_from_valid_status_report(self) -> None:
        raw = make_raw_status_report()
        workflow = {
            "opencode_config": {"test-only": {"sha256": "a" * 64}},
            "rea_skills": {},
        }
        snapshot = rea.snapshot_from_status_report(raw, "7.1.0", workflow)
        self.assertEqual(snapshot["version"], "7.1.0")
        self.assertEqual(snapshot["status_report_sha256"], sha256(raw))
        self.assertEqual(snapshot["status_report_byte_length"], len(raw))
        self.assertTrue(snapshot["ok"])
        self.assertEqual(snapshot["exit_code"], 0)
        self.assertEqual(
            snapshot["tool_versions"],
            {"rea": "7.1.0", "kuna": "1.1000", "ghidra": "11.4"},
        )
        self.assertEqual(snapshot["tool_summaries"]["rea"]["detail"], "ready")
        self.assertEqual(
            snapshot["tool_summaries"]["ghidra"]["secret_token"], "<redacted>"
        )
        self.assertEqual(snapshot["workflow_config"], workflow)
        self.assertEqual(
            snapshot["workflow_config_sha256"], strict_json.canonical_sha256(workflow)
        )
        self.assertTrue(snapshot["session_evidence"])
        self.assertNotIn("must-not-leak", strict_json.dumps(snapshot))

    def test_live_shaped_checks_derive_versions_from_summary_and_detail(self) -> None:
        report = {
            "ok": True,
            "exit_code": 0,
            "checks": [
                {
                    "id": "rea",
                    "status": "ok",
                    "summary": "REA 7.1.0",
                    "detail": "/etc/profiles/per-user/winona/bin/rea",
                },
                {
                    "id": "hcli",
                    "status": "ok",
                    "summary": "HCLI 0.29.3",
                    "detail": "/usr/bin/hcli",
                },
                {
                    "id": "kuna",
                    "status": "ok",
                    "summary": "Kuna 1.1000",
                    "detail": "/opt/kuna/bin/kuna",
                },
                {
                    "id": "kuna-fallback",
                    "status": "ok",
                    "summary": "Kuna: kuna",
                    "detail": "/opt/tools/python3.14/bin/rea",
                },
                {
                    "id": "detail-version",
                    "status": "ok",
                    "summary": "kuna",
                    "detail": "installed version 1.1000",
                },
                {
                    "id": "detail-fallback",
                    "status": "ok",
                    "summary": "   ",
                    "detail": "  plain detail  ",
                },
                {
                    "id": "unknown",
                    "status": "ok",
                    "summary": "",
                    "detail": "",
                },
                {
                    "id": "explicit-wins",
                    "status": "ok",
                    "version": "7.1.0",
                    "tool_version": "9.9.9",
                    "summary": "REA 8.8.8",
                },
            ],
        }
        raw = strict_json.dumps(report).encode("utf-8")
        snapshot = rea.snapshot_from_status_report(raw, "7.1.0", {})
        self.assertEqual(
            snapshot["tool_versions"],
            {
                "rea": "7.1.0",
                "hcli": "0.29.3",
                "kuna": "1.1000",
                "kuna-fallback": "Kuna: kuna",
                "detail-version": "1.1000",
                "detail-fallback": "plain detail",
                "unknown": "unknown",
                "explicit-wins": "7.1.0",
            },
        )

    def test_snapshot_accepts_checks_object_and_rejects_unhealthy_or_malformed(self) -> None:
        object_report = {
            "ok": True,
            "exit_code": 0,
            "checks": {
                "rea": {"status": "ok", "version": "7.1.0"},
                "kuna": {"status": "ok", "version": "1.1000"},
            },
        }
        raw = strict_json.dumps(object_report).encode("utf-8")
        snapshot = rea.snapshot_from_status_report(raw, "7.1.0", {})
        self.assertEqual(snapshot["tool_versions"]["kuna"], "1.1000")

        bad_reports = []
        for mutation in (
            lambda report: report.update(ok=False),
            lambda report: report.update(ok=1),
            lambda report: report.update(exit_code=1),
            lambda report: report.update(exit_code=True),
            lambda report: report.pop("checks"),
            lambda report: report.update(checks=[]),
            lambda report: report["checks"][0].update(status="action-needed"),
            lambda report: report["checks"][0].pop("status"),
        ):
            report = make_status_report_dict()
            mutation(report)
            bad_reports.append(strict_json.dumps(report).encode("utf-8"))
        bad_reports.extend(
            [
                b'{"ok": true, "ok": true, "exit_code": 0, "checks": []}',
                b'{"ok": true, "exit_code": 0, "checks": NaN}',
                b"{malformed",
            ]
        )
        for raw_bad in bad_reports:
            with self.assertRaises((rea.ReaError, strict_json.StrictJSONError)):
                rea.snapshot_from_status_report(raw_bad, "7.1.0", {})
        with self.assertRaises(TypeError):
            rea.snapshot_from_status_report("text not bytes", "7.1.0", {})
        with self.assertRaises(rea.ReaError):
            rea.snapshot_from_status_report(make_raw_status_report(), "", {})

    def test_workflow_config_hashes_only_hash_content(self) -> None:
        config = self.tmp / "opencode.json"
        config.write_text('{"token": "super-secret-config-value"}', encoding="utf-8")
        skill_dir = self.tmp / "reverse-engineer-anything"
        (skill_dir / "nested").mkdir(parents=True)
        skill_file = skill_dir / "SKILL.md"
        skill_file.write_text("test-only skill content with secret sk-test-123", encoding="utf-8")
        nested_file = skill_dir / "nested" / "tool.md"
        nested_file.write_text("test-only nested skill", encoding="utf-8")

        hashes = rea.collect_workflow_config_hashes(
            opencode_config_paths=[config, self.tmp / "missing-config.json"],
            rea_skill_paths=[skill_dir, self.tmp / "missing-skill"],
        )
        self.assertNotIn("super-secret-config-value", strict_json.dumps(hashes))
        self.assertNotIn("sk-test-123", strict_json.dumps(hashes))
        config_entry = hashes["opencode_config"][str(config)]
        self.assertEqual(config_entry["sha256"], sha256(config.read_bytes()))
        self.assertEqual(config_entry["byte_length"], len(config.read_bytes()))
        self.assertEqual(
            hashes["rea_skills"]["reverse-engineer-anything/SKILL.md"]["sha256"],
            sha256(skill_file.read_bytes()),
        )
        self.assertEqual(
            hashes["rea_skills"]["reverse-engineer-anything/nested/tool.md"]["sha256"],
            sha256(nested_file.read_bytes()),
        )

    def test_capture_rea_snapshot_with_fake_runner(self) -> None:
        raw = make_raw_status_report()
        config = self.tmp / "opencode.json"
        config.write_text("{}", encoding="utf-8")
        skill_dir = self.tmp / "skill"
        skill_dir.mkdir()
        (skill_dir / "SKILL.md").write_text("skill", encoding="utf-8")
        calls: list[list[str]] = []

        def runner(args: list[str]):
            calls.append(args)
            if args == list(rea.STATUS_COMMAND):
                return SimpleNamespace(returncode=0, stdout=raw, stderr=b"")
            if args == list(rea.VERSION_COMMAND):
                return SimpleNamespace(returncode=0, stdout=b"rea 7.1.0\n", stderr=b"")
            raise AssertionError(f"unexpected command: {args}")

        snapshot = rea.capture_rea_snapshot(
            runner,
            opencode_config_paths=[config],
            rea_skill_paths=[skill_dir],
        )
        self.assertEqual(calls, [list(rea.STATUS_COMMAND), list(rea.VERSION_COMMAND)])
        self.assertEqual(snapshot["version"], "7.1.0")
        self.assertEqual(snapshot["status_report_sha256"], sha256(raw))

        def failing_status(args: list[str]):
            return SimpleNamespace(returncode=2, stdout=b"", stderr=b"status failure")

        with self.assertRaises(rea.ReaStatusError):
            rea.capture_rea_snapshot(
                failing_status,
                opencode_config_paths=[],
                rea_skill_paths=[],
            )

        def failing_version(args: list[str]):
            if args == list(rea.STATUS_COMMAND):
                return (0, raw, b"")
            return (0, b"not a version\n", b"")

        with self.assertRaises(rea.ReaStatusError):
            rea.capture_rea_snapshot(
                failing_version,
                opencode_config_paths=[],
                rea_skill_paths=[],
            )


class ManifestTests(FixtureMixin, IsolatedTestCase):
    def make_manifest_inputs(self) -> dict:
        return {
            "artifact_id": "artifact-test-1",
            "kind": "reference-export",
            "operator": "test-only operator",
            "app": {
                "name": "Camera Raw",
                "version": "15.4",
                "build": "15.4.0",
                "build_id": "build-1",
                "process_version": "15.4",
            },
            "environment": {
                "operating_system": "test-only OS",
                "gpu": "test-only GPU",
                "color_settings": "sRGB IEC61966-2.1",
                "display_profile": "test-only display profile",
                "license_environment": "test-only license environment",
            },
            "input": {
                "sha256": "1" * 64,
                "kind": "synthetic-tiff",
                "width": 16,
                "height": 16,
                "bit_depth": 16,
            },
            "settings": {"sha256": "2" * 64, "process_version": "15.4"},
            "outputs": [
                {
                    "sha256": "3" * 64,
                    "format": "tiff",
                    "color_space": "sRGB",
                    "bit_depth": 16,
                    "byte_length": 1234,
                    "restricted": True,
                }
            ],
            "created_utc": "2026-12-15T00:00:00Z",
        }

    def test_build_and_validate_valid_manifest_uses_gate_and_snapshot(self) -> None:
        fixture = self.make_gate_fixture()
        snapshot = self.make_rea_snapshot()
        manifest_data = manifest.build_manifest(
            gate=fixture["record"],
            rea_snapshot=snapshot,
            **self.make_manifest_inputs(),
        )
        self.assertEqual(manifest_data["permission_reference"], "PERM-TEST-1")
        self.assertEqual(manifest_data["counsel_rule_version"], "COUNSEL-TEST-1")
        self.assertEqual(
            manifest_data["rea"],
            {
                "version": "7.1.0",
                "tool_versions": snapshot["tool_versions"],
                "status_report_sha256": snapshot["status_report_sha256"],
                "session_evidence": snapshot["session_evidence"],
            },
        )
        self.assertEqual(
            manifest_data["restricted_store"], fixture["record"]["restricted_store"]
        )
        manifest.validate_manifest(manifest_data)
        manifest_path = self.tmp / "manifest.json"
        manifest_path.write_text(
            strict_json.dumps(manifest_data, indent=2) + "\n", encoding="utf-8"
        )
        manifest.validate_manifest(manifest_path)

        without_build_id = strict_json.loads(strict_json.dumps(manifest_data))
        del without_build_id["app"]["build_id"]
        manifest.validate_manifest(without_build_id)

    def test_missing_license_environment_and_invalid_manifest_rejected(self) -> None:
        fixture = self.make_gate_fixture()
        snapshot = self.make_rea_snapshot()
        inputs = self.make_manifest_inputs()
        del inputs["environment"]["license_environment"]
        with self.assertRaises(schema.SchemaValidationError) as missing:
            manifest.build_manifest(
                gate=fixture["record"], rea_snapshot=snapshot, **inputs
            )
        self.assertIn("$.environment.license_environment", str(missing.exception))

        invalid_inputs = self.make_manifest_inputs()
        invalid_inputs["kind"] = "unknown-kind"
        with self.assertRaises(schema.SchemaValidationError):
            manifest.build_manifest(
                gate=fixture["record"], rea_snapshot=snapshot, **invalid_inputs
            )

        valid_manifest = manifest.build_manifest(
            gate=fixture["record"],
            rea_snapshot=snapshot,
            **self.make_manifest_inputs(),
        )
        with_extra = strict_json.loads(strict_json.dumps(valid_manifest))
        with_extra["unexpected"] = True
        with self.assertRaises(schema.SchemaValidationError):
            manifest.validate_manifest(with_extra)

    def test_manifest_strict_json_rejection(self) -> None:
        fixture = self.make_gate_fixture()
        snapshot = self.make_rea_snapshot()
        valid_manifest = manifest.build_manifest(
            gate=fixture["record"],
            rea_snapshot=snapshot,
            **self.make_manifest_inputs(),
        )

        duplicate_path = self.tmp / "duplicate-manifest.json"
        duplicate_path.write_bytes(
            b'{"schema_version": 1, "schema_version": 1}'
        )
        with self.assertRaises(strict_json.StrictJSONError):
            manifest.validate_manifest(duplicate_path)

        nan_path = self.tmp / "nan-manifest.json"
        nan_path.write_bytes(b'{"schema_version": 1, "metrics": {"x": NaN}}')
        with self.assertRaises(strict_json.StrictJSONError):
            manifest.validate_manifest(nan_path)

        nan_manifest = strict_json.loads(strict_json.dumps(valid_manifest))
        nan_manifest["metrics"] = {"x": float("nan")}
        with self.assertRaises(strict_json.StrictJSONError):
            manifest.validate_manifest(nan_manifest)

    def test_write_manifest_requires_approved_gate_and_matching_store(self) -> None:
        fixture = self.make_gate_fixture()
        snapshot = self.make_rea_snapshot()
        manifest_data = manifest.build_manifest(
            gate=fixture["record"],
            rea_snapshot=snapshot,
            **self.make_manifest_inputs(),
        )
        written = manifest.write_manifest(
            fixture["store"],
            "manifests/test.json",
            manifest_data,
            fixture["gate_path"],
        )
        self.assertEqual(written, manifest_data)
        stored = strict_json.load_bytes(
            fixture["store"].read_bytes("manifests/test.json")
        )
        self.assertEqual(stored, manifest_data)
        self.assertEqual(
            (fixture["store"].root / "manifests" / "test.json").stat().st_mode & 0o777,
            0o600,
        )
        with self.assertRaises(FileExistsError):
            manifest.write_manifest(
                fixture["store"],
                "manifests/test.json",
                manifest_data,
                fixture["gate_path"],
            )

        candidate = gate.create_candidate_gate_record(
            "PERM-TEST-1",
            "COUNSEL-TEST-1",
            fixture["record"]["restricted_store"],
            "c" * 64,
            operator="test-only operator",
        )
        candidate_path = self.tmp / "candidate-gate.json"
        candidate_path.write_text(strict_json.dumps(candidate), encoding="utf-8")
        with self.assertRaises(gate.GateNotApprovedError):
            manifest.write_manifest(
                fixture["store"],
                "manifests/candidate.json",
                manifest_data,
                candidate_path,
            )
        self.assertFalse(fixture["store"].exists("manifests/candidate.json"))

        second_store = self.make_store("store2")
        with self.assertRaises(manifest.ManifestWriteError):
            manifest.write_manifest(
                second_store,
                "manifests/wrong-store.json",
                manifest_data,
                fixture["gate_path"],
            )
        self.assertFalse(second_store.exists("manifests/wrong-store.json"))

        mismatched_manifest = strict_json.loads(strict_json.dumps(manifest_data))
        mismatched_manifest["restricted_store"]["path"] = str(second_store.root)
        with self.assertRaises(manifest.ManifestWriteError):
            manifest.write_manifest(
                fixture["store"],
                "manifests/mismatched-store.json",
                mismatched_manifest,
                fixture["gate_path"],
            )
        self.assertFalse(fixture["store"].exists("manifests/mismatched-store.json"))

    def test_write_manifest_rejects_gate_hash_mismatch_without_writing(self) -> None:
        fixture = self.make_gate_fixture()
        snapshot = self.make_rea_snapshot()
        manifest_data = manifest.build_manifest(
            gate=fixture["record"],
            rea_snapshot=snapshot,
            **self.make_manifest_inputs(),
        )
        # Tamper with the permission record after the gate was approved.
        (fixture["store"].root / "permission.md").write_bytes(
            b"tampered permission record"
        )
        with self.assertRaises(gate.GateValidationError):
            manifest.write_manifest(
                fixture["store"],
                "manifests/refused.json",
                manifest_data,
                fixture["gate_path"],
            )
        self.assertFalse(fixture["store"].exists("manifests/refused.json"))

    def test_restricted_outputs_require_approved_gate(self) -> None:
        fixture = self.make_gate_fixture()
        source = self.tmp / "render.bin"
        source.write_bytes(b"test-only restricted render")
        result = manifest.write_restricted_file(
            fixture["store"], "outputs/render.bin", source, fixture["gate_path"]
        )
        self.assertEqual(result["sha256"], sha256(b"test-only restricted render"))
        self.assertEqual(
            fixture["store"].read_bytes("outputs/render.bin"),
            b"test-only restricted render",
        )

        candidate = gate.create_candidate_gate_record(
            "PERM-TEST-1",
            "COUNSEL-TEST-1",
            fixture["record"]["restricted_store"],
            "c" * 64,
        )
        candidate_path = self.tmp / "candidate-gate.json"
        candidate_path.write_text(strict_json.dumps(candidate), encoding="utf-8")
        with self.assertRaises(gate.GateNotApprovedError):
            manifest.write_restricted_file(
                fixture["store"],
                "outputs/candidate.bin",
                source,
                candidate_path,
            )
        self.assertFalse(fixture["store"].exists("outputs/candidate.bin"))
        with self.assertRaises(gate.GateNotApprovedError):
            manifest.write_restricted_bytes(
                fixture["store"],
                "outputs/candidate-bytes.bin",
                b"nope",
                candidate_path,
            )
        self.assertFalse(fixture["store"].exists("outputs/candidate-bytes.bin"))


if __name__ == "__main__":
    unittest.main()
