#!/usr/bin/env python3
"""Run one Lightroom Classic develop/export row through the managed plugin.

The matrix driver calls this script as a subprocess. It copies the input into
the Windows work tree, writes a Lua job for the C41 Reference Driver plugin,
waits for the rendered file, and copies it to the requested output path.
"""

from __future__ import annotations

import argparse
import errno
import json
import math
import os
import re
import secrets
import shutil
import sys
import time
from pathlib import Path
from typing import Any

DEFAULT_WINDOWS_ROOT = r"C:\c41ref"
DEFAULT_WSL_ROOT = "/mnt/c/c41ref"
RESULT_MARKER = "\n<<<C41_DONE>>>\n"


class DriverError(RuntimeError):
    pass


def retry_os(operation, *, attempts: int = 40, delay: float = 0.1):
    """Retry transient filesystem errors on the Windows drvfs mount."""
    for attempt in range(attempts):
        try:
            return operation()
        except OSError as exc:
            if exc.errno in (errno.ENODATA, errno.EAGAIN, errno.EBUSY, errno.ESTALE) and attempt + 1 < attempts:
                time.sleep(delay)
                continue
            raise


def win_path(windows_root: str, *parts: str) -> str:
    root = windows_root.rstrip("\\/")
    joined = "\\".join(part.strip("\\/") for part in parts if part)
    return f"{root}\\{joined}" if joined else root


def lua_string(value: str) -> str:
    escaped = []
    for ch in value:
        code = ord(ch)
        if ch == "\\":
            escaped.append("\\\\")
        elif ch == '"':
            escaped.append('\\"')
        elif ch == "\n":
            escaped.append("\\n")
        elif ch == "\r":
            escaped.append("\\r")
        elif ch == "\t":
            escaped.append("\\t")
        elif code < 0x20 or code == 0x7F:
            escaped.append(f"\\{code:03d}")
        else:
            escaped.append(ch)
    return '"' + "".join(escaped) + '"'


def lua_value(value: Any, indent: int = 0) -> str:
    if value is None:
        return "nil"
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, int):
        return str(value)
    if isinstance(value, float):
        if not math.isfinite(value):
            raise DriverError(f"non-finite number in settings: {value!r}")
        return repr(value)
    if isinstance(value, str):
        return lua_string(value)
    if isinstance(value, list):
        if not value:
            return "{}"
        pad = "  " * (indent + 1)
        body = ",\n".join(pad + lua_value(item, indent + 1) for item in value)
        return "{\n" + body + "\n" + "  " * indent + "}"
    if isinstance(value, dict):
        if not value:
            return "{}"
        pad = "  " * (indent + 1)
        items = []
        for key in sorted(value, key=str):
            if not isinstance(key, str) or not key:
                raise DriverError("settings object keys must be non-empty strings")
            items.append(f"{pad}[{lua_string(key)}] = {lua_value(value[key], indent + 1)}")
        return "{\n" + ",\n".join(items) + "\n" + "  " * indent + "}"
    raise DriverError(f"unsupported settings value type: {type(value).__name__}")


def build_export_settings(
    settings: dict[str, Any], windows_output_dir: str
) -> dict[str, Any]:
    export = dict(settings.get("export") or {})
    defaults = {
        "LR_export_destinationType": "specificFolder",
        "LR_export_useSubfolder": False,
        "LR_collisionHandling": "overwrite",
        "LR_reimportExportedPhoto": False,
        "LR_useWatermark": False,
        "LR_size_doConstrain": False,
        "LR_outputSharpeningOn": False,
    }
    for key, value in defaults.items():
        export.setdefault(key, value)
    export["LR_export_destinationType"] = "specificFolder"
    export["LR_export_destinationPathPrefix"] = windows_output_dir
    export["LR_export_useSubfolder"] = False
    return export


def write_lua_job(
    job_path: Path,
    job: dict[str, Any],
) -> None:
    text = "return {\n"
    for key in sorted(job):
        text += f"  [{lua_string(key)}] = {lua_value(job[key], 1)},\n"
    text += "}\n"
    tmp = job_path.with_suffix(".tmp")
    tmp.write_text(text, encoding="utf-8")
    os.replace(tmp, job_path)


def run(args: argparse.Namespace) -> None:
    settings = json.loads(Path(args.settings).read_text(encoding="utf-8"))
    if not isinstance(settings, dict):
        raise DriverError("settings JSON must be an object")
    process_version = settings.get("process_version")
    if not isinstance(process_version, str) or not process_version:
        raise DriverError("settings.process_version is required")
    develop = dict(settings.get("develop") or {})
    develop.setdefault("ProcessVersion", process_version)

    windows_root = args.windows_root
    wsl_root = Path(args.wsl_root)
    jobs_dir = wsl_root / "jobs"
    results_dir = jobs_dir / "results"
    work_inputs = wsl_root / "work" / "inputs" / args.build_id
    work_outputs = wsl_root / "work" / "outputs" / args.build_id / args.row_id
    jobs_dir.mkdir(parents=True, exist_ok=True)
    results_dir.mkdir(parents=True, exist_ok=True)
    work_inputs.mkdir(parents=True, exist_ok=True)
    if work_outputs.exists():
        shutil.rmtree(work_outputs)
    work_outputs.mkdir(parents=True)

    input_path = Path(args.input)
    suffix = "".join(input_path.suffixes) or ".bin"
    token = secrets.token_hex(4)
    input_name = f"{args.build_id}__{args.row_id}__{token}{suffix}"
    staged_input = work_inputs / input_name
    retry_os(lambda: shutil.copy2(input_path, staged_input))

    windows_output_dir = win_path(
        windows_root, "work", "outputs", args.build_id, args.row_id
    )
    result_name = f"{args.build_id}__{args.row_id}.txt"
    result_path = results_dir / result_name
    if result_path.exists():
        result_path.unlink()

    job = {
        "id": f"{args.build_id}/{args.row_id}",
        "input": win_path(windows_root, "work", "inputs", args.build_id, input_name),
        "output_dir": windows_output_dir,
        "result": win_path(windows_root, "jobs", "results", result_name),
        "develop": develop,
        "export": build_export_settings(settings, windows_output_dir),
    }
    write_lua_job(jobs_dir / "job.lua", job)

    deadline = time.monotonic() + args.timeout
    result_text = ""
    while time.monotonic() < deadline:
        if result_path.exists():
            try:
                result_text = retry_os(lambda: result_path.read_text(encoding="utf-8", errors="replace"))
            except OSError:
                result_text = ""
            if result_text.startswith("ERROR\n") and RESULT_MARKER in result_text:
                break
            if result_text.startswith("OK\n") and RESULT_MARKER in result_text:
                break
        time.sleep(0.25)
    else:
        raise DriverError(
            f"timed out waiting for Lightroom result {result_path}; "
            "check that Lightroom Classic and the C41 Reference Driver plugin are running"
        )

    if not result_text.startswith("OK\n"):
        raise DriverError(result_text.split(RESULT_MARKER, 1)[0].strip())

    rendered_files = retry_os(
        lambda: sorted(
            path for path in work_outputs.iterdir()
            if path.is_file() and not path.name.startswith(".")
        )
    )
    if len(rendered_files) != 1:
        raise DriverError(
            f"expected one Lightroom rendered file in {work_outputs}, found {rendered_files!r}"
        )
    destination = Path(args.output)
    destination.parent.mkdir(parents=True, exist_ok=True)
    retry_os(lambda: shutil.copyfile(rendered_files[0], destination))


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", required=True)
    parser.add_argument("--settings", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--row-id", required=True)
    parser.add_argument("--build-id", required=True)
    parser.add_argument("--cell", required=True)
    parser.add_argument("--windows-root", default=os.environ.get("C41_LIGHTROOM_WINDOWS_ROOT", DEFAULT_WINDOWS_ROOT))
    parser.add_argument("--wsl-root", default=os.environ.get("C41_LIGHTROOM_WSL_ROOT", DEFAULT_WSL_ROOT))
    parser.add_argument("--timeout", type=float, default=120.0)
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        run(args)
    except (DriverError, OSError, ValueError) as exc:
        print(f"lightroom_driver: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
