"""Restricted reference-store helper.

The store performs directory-relative openat-style traversal with
``O_DIRECTORY | O_NOFOLLOW``, creates directories with mode 0700 and files with
mode 0600, verifies metadata with ``fstat``, and never overwrites existing
files. It deliberately has no environment or home-directory defaults.
"""

from __future__ import annotations

import errno
import hashlib
import os
import stat
from pathlib import Path
from typing import Any, Iterable

try:
    from . import strict_json
except ImportError:  # pragma: no cover - direct module import path
    import strict_json


_DEFAULT_REPO_ROOT = Path(__file__).resolve().parents[2]
_READ_CHUNK = 1024 * 1024


class RestrictedStoreError(ValueError):
    """Raised when a path or store invariant violates restricted-store rules."""


def _is_within(child: Path, parent: Path) -> bool:
    try:
        child.relative_to(parent)
    except ValueError:
        return False
    return True


def _paths_overlap(first: str, second: str) -> bool:
    a = Path(first)
    b = Path(second)
    return _is_within(a, b) or _is_within(b, a)


def _parse_child_parts(rel_path: str | os.PathLike[str]) -> tuple[str, ...]:
    try:
        raw = os.fspath(rel_path)
    except TypeError as exc:
        raise RestrictedStoreError("child path must be a string or path") from exc
    if not isinstance(raw, str):
        raise RestrictedStoreError("child path must be text, not bytes")
    if not raw:
        raise RestrictedStoreError("child path must not be empty")
    if "\x00" in raw:
        raise RestrictedStoreError("child path contains a NUL byte")
    if os.path.isabs(raw) or raw.startswith("/"):
        raise RestrictedStoreError(f"absolute child path is not allowed: {raw!r}")
    parts = raw.split("/")
    for part in parts:
        if part in ("", ".", ".."):
            raise RestrictedStoreError(
                f"child path must not contain empty, '.', or '..' parts: {raw!r}"
            )
    return tuple(parts)


def _write_all(fd: int, data: bytes) -> None:
    view = memoryview(data)
    offset = 0
    while offset < len(view):
        written = os.write(fd, view[offset:])
        if written <= 0:
            raise OSError("short write")
        offset += written


def _read_all(fd: int) -> bytes:
    chunks: list[bytes] = []
    while True:
        chunk = os.read(fd, _READ_CHUNK)
        if not chunk:
            break
        chunks.append(chunk)
    return b"".join(chunks)


class RestrictedStore:
    """An access-controlled store rooted outside the public repository."""

    def __init__(
        self,
        root: str | os.PathLike[str],
        repo_root: str | os.PathLike[str] | None = None,
    ) -> None:
        raw_root = os.fspath(root)
        if not isinstance(raw_root, str):
            raise RestrictedStoreError("store root must be a text path")
        if not raw_root or "\x00" in raw_root:
            raise RestrictedStoreError("store root must be a non-empty path")
        absolute_root = os.path.abspath(raw_root)

        repo_input = (
            os.fspath(repo_root) if repo_root is not None else str(_DEFAULT_REPO_ROOT)
        )
        if not isinstance(repo_input, str):
            raise RestrictedStoreError("repository root must be a text path")
        repo_real = os.path.realpath(repo_input)

        try:
            root_lstat = os.lstat(absolute_root)
        except FileNotFoundError:
            root_lstat = None
        except OSError as exc:
            raise RestrictedStoreError(
                f"cannot inspect restricted store root: {exc}"
            ) from exc

        if root_lstat is not None and stat.S_ISLNK(root_lstat.st_mode):
            raise RestrictedStoreError("restricted store root must not be a symlink")

        if root_lstat is not None:
            real_root = os.path.realpath(absolute_root)
        else:
            real_parent = os.path.realpath(os.path.dirname(absolute_root))
            real_root = os.path.join(real_parent, os.path.basename(absolute_root))

        if _paths_overlap(real_root, repo_real):
            raise RestrictedStoreError(
                "restricted store must be outside and must not contain the public repository"
            )

        created_root = False
        if root_lstat is None:
            parent = os.path.dirname(real_root)
            if not os.path.isdir(parent):
                raise RestrictedStoreError(
                    "restricted store parent directory must already exist"
                )
            try:
                os.mkdir(real_root, 0o700)
                created_root = True
            except FileNotFoundError as exc:
                raise RestrictedStoreError(
                    "restricted store parent directory must already exist"
                ) from exc
            except FileExistsError:
                created_root = False
            except OSError as exc:
                raise RestrictedStoreError(
                    f"cannot create restricted store root: {exc}"
                ) from exc

        try:
            root_fd = os.open(
                real_root,
                os.O_RDONLY
                | os.O_DIRECTORY
                | os.O_NOFOLLOW
                | os.O_CLOEXEC,
            )
        except OSError as exc:
            raise RestrictedStoreError(
                f"cannot open restricted store root without following symlinks: {exc}"
            ) from exc

        try:
            if created_root:
                os.fchmod(root_fd, 0o700)
            self._verify_dir_fd(root_fd, "restricted store root")
        except Exception:
            os.close(root_fd)
            raise

        self.root = Path(real_root)
        self.repo_root = Path(repo_real)
        self._root_fd: int | None = root_fd

    @classmethod
    def init(
        cls,
        root: str | os.PathLike[str],
        repo_root: str | os.PathLike[str] | None = None,
    ) -> "RestrictedStore":
        """Initialize a restricted store with an explicit root path."""
        return cls(root, repo_root=repo_root)

    def close(self) -> None:
        fd = self._root_fd
        if fd is not None:
            self._root_fd = None
            os.close(fd)

    def __enter__(self) -> "RestrictedStore":
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close()

    def __del__(self) -> None:
        try:
            self.close()
        except Exception:
            pass

    def _root(self) -> int:
        if self._root_fd is None:
            raise RestrictedStoreError("restricted store is closed")
        return self._root_fd

    def _verify_dir_fd(self, fd: int, label: str) -> None:
        info = os.fstat(fd)
        if not stat.S_ISDIR(info.st_mode):
            raise RestrictedStoreError(f"{label} is not a directory")
        if info.st_uid != os.geteuid():
            raise RestrictedStoreError(f"{label} is not owned by the current user")
        if stat.S_IMODE(info.st_mode) != 0o700:
            raise RestrictedStoreError(
                f"{label} must have mode 0700, got {stat.S_IMODE(info.st_mode):04o}"
            )

    def _verify_file_fd(
        self,
        fd: int,
        label: str,
        *,
        expected_length: int | None = None,
    ) -> None:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode):
            raise RestrictedStoreError(f"{label} is not a regular file")
        if info.st_uid != os.geteuid():
            raise RestrictedStoreError(f"{label} is not owned by the current user")
        if stat.S_IMODE(info.st_mode) != 0o600:
            raise RestrictedStoreError(
                f"{label} must have mode 0600, got {stat.S_IMODE(info.st_mode):04o}"
            )
        if info.st_nlink != 1:
            raise RestrictedStoreError(f"{label} must not be hard-linked")
        if expected_length is not None and info.st_size != expected_length:
            raise RestrictedStoreError(
                f"{label} size mismatch: expected {expected_length}, got {info.st_size}"
            )

    @staticmethod
    def _translate_os_error(exc: OSError, label: str) -> Exception:
        if exc.errno in (errno.ELOOP, errno.ENOTDIR):
            return RestrictedStoreError(
                f"{label}: symlink or non-directory in path: {exc}"
            )
        return exc

    def _open_dir_parts(
        self,
        parts: Iterable[str],
        *,
        create: bool,
    ) -> int:
        try:
            current = os.dup(self._root())
        except OSError as exc:
            raise RestrictedStoreError(f"cannot duplicate store root descriptor: {exc}") from exc

        try:
            for part in parts:
                open_flags = (
                    os.O_RDONLY
                    | os.O_DIRECTORY
                    | os.O_NOFOLLOW
                    | os.O_CLOEXEC
                )
                created = False
                try:
                    next_fd = os.open(part, open_flags, dir_fd=current)
                except FileNotFoundError:
                    if not create:
                        raise
                    try:
                        os.mkdir(part, 0o700, dir_fd=current)
                        created = True
                    except FileExistsError:
                        pass
                    except OSError as exc:
                        raise RestrictedStoreError(
                            f"cannot create store directory {part!r}: {exc}"
                        ) from exc
                    try:
                        next_fd = os.open(part, open_flags, dir_fd=current)
                    except OSError as exc:
                        raise self._translate_os_error(
                            exc, f"store directory {part!r}"
                        ) from exc
                except OSError as exc:
                    raise self._translate_os_error(
                        exc, f"store directory {part!r}"
                    ) from exc

                if created:
                    try:
                        os.fchmod(next_fd, 0o700)
                    except OSError as exc:
                        os.close(next_fd)
                        raise RestrictedStoreError(
                            f"cannot set mode on store directory {part!r}: {exc}"
                        ) from exc
                try:
                    self._verify_dir_fd(next_fd, f"store directory {part!r}")
                except Exception:
                    os.close(next_fd)
                    raise
                os.close(current)
                current = next_fd
            return current
        except Exception:
            os.close(current)
            raise

    def _open_parent(
        self,
        rel_path: str | os.PathLike[str],
        *,
        create: bool,
    ) -> tuple[int, str]:
        parts = _parse_child_parts(rel_path)
        parent_parts = parts[:-1]
        filename = parts[-1]
        parent_fd = self._open_dir_parts(parent_parts, create=create)
        return parent_fd, filename

    def ensure_dirs(self, *rel_paths: Any) -> None:
        """Create one or more private directory paths inside the store."""
        if not rel_paths:
            raise RestrictedStoreError("ensure_dirs requires at least one path")
        paths: list[Any]
        if len(rel_paths) == 1 and not isinstance(
            rel_paths[0], (str, os.PathLike)
        ) and isinstance(rel_paths[0], Iterable):
            paths = list(rel_paths[0])
        else:
            paths = list(rel_paths)
        for rel_path in paths:
            parts = _parse_child_parts(rel_path)
            fd = self._open_dir_parts(parts, create=True)
            os.close(fd)

    def write_bytes(
        self,
        rel_path: str | os.PathLike[str],
        data: bytes | bytearray | memoryview,
    ) -> None:
        """Create a new file exclusively with mode 0600 and never overwrite."""
        if not isinstance(data, (bytes, bytearray, memoryview)):
            raise TypeError("write_bytes expects bytes-like data")
        payload = bytes(data)
        parent_fd, filename = self._open_parent(rel_path, create=True)
        fd: int | None = None
        created = False
        try:
            try:
                fd = os.open(
                    filename,
                    os.O_WRONLY
                    | os.O_CREAT
                    | os.O_EXCL
                    | os.O_NOFOLLOW
                    | os.O_CLOEXEC,
                    0o600,
                    dir_fd=parent_fd,
                )
                created = True
            except FileExistsError:
                raise
            except OSError as exc:
                raise self._translate_os_error(
                    exc, f"store file {filename!r}"
                ) from exc
            os.fchmod(fd, 0o600)
            _write_all(fd, payload)
            self._verify_file_fd(
                fd, f"store file {filename!r}", expected_length=len(payload)
            )
        except Exception:
            if fd is not None:
                os.close(fd)
                fd = None
            if created:
                try:
                    os.unlink(filename, dir_fd=parent_fd)
                except OSError:
                    pass
            raise
        finally:
            if fd is not None:
                os.close(fd)
            os.close(parent_fd)

    def write_json(self, rel_path: str | os.PathLike[str], value: Any) -> None:
        """Write strict JSON to a new restricted file."""
        payload = strict_json.dumps_bytes(value, indent=2, trailing_newline=True)
        self.write_bytes(rel_path, payload)

    def read_bytes(self, rel_path: str | os.PathLike[str]) -> bytes:
        """Read a restricted regular file without following symlinks."""
        parent_fd, filename = self._open_parent(rel_path, create=False)
        fd: int | None = None
        try:
            try:
                fd = os.open(
                    filename,
                    os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC,
                    dir_fd=parent_fd,
                )
            except OSError as exc:
                raise self._translate_os_error(
                    exc, f"store file {filename!r}"
                ) from exc
            self._verify_file_fd(fd, f"store file {filename!r}")
            return _read_all(fd)
        finally:
            if fd is not None:
                os.close(fd)
            os.close(parent_fd)

    def exists(self, rel_path: str | os.PathLike[str]) -> bool:
        """Return whether a regular restricted file exists, rejecting symlinks."""
        parts = _parse_child_parts(rel_path)
        try:
            parent_fd = self._open_dir_parts(parts[:-1], create=False)
        except FileNotFoundError:
            return False
        try:
            try:
                info = os.stat(parts[-1], dir_fd=parent_fd, follow_symlinks=False)
            except FileNotFoundError:
                return False
            except OSError as exc:
                raise self._translate_os_error(
                    exc, f"store file {parts[-1]!r}"
                ) from exc
            if stat.S_ISLNK(info.st_mode):
                raise RestrictedStoreError(
                    f"store path must not be a symlink: {rel_path!r}"
                )
            return stat.S_ISREG(info.st_mode)
        finally:
            os.close(parent_fd)

    def store_file(
        self,
        rel_path: str | os.PathLike[str],
        source_path: str | os.PathLike[str],
    ) -> dict[str, Any]:
        """Copy a regular source file into the store and return hash and length."""
        source_raw = os.fspath(source_path)
        if not isinstance(source_raw, str):
            raise RestrictedStoreError("source path must be text")
        if not source_raw or "\x00" in source_raw:
            raise RestrictedStoreError("source path must be a non-empty path")

        try:
            source_fd = os.open(
                source_raw, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC
            )
        except OSError as exc:
            if exc.errno == errno.ELOOP:
                raise RestrictedStoreError(
                    "source file must not be a symlink"
                ) from exc
            raise
        try:
            source_info = os.fstat(source_fd)
            if not stat.S_ISREG(source_info.st_mode):
                raise RestrictedStoreError("source must be a regular file")

            parent_fd, filename = self._open_parent(rel_path, create=True)
            destination_fd: int | None = None
            created = False
            try:
                try:
                    destination_fd = os.open(
                        filename,
                        os.O_WRONLY
                        | os.O_CREAT
                        | os.O_EXCL
                        | os.O_NOFOLLOW
                        | os.O_CLOEXEC,
                        0o600,
                        dir_fd=parent_fd,
                    )
                    created = True
                except FileExistsError:
                    raise
                except OSError as exc:
                    raise self._translate_os_error(
                        exc, f"store file {filename!r}"
                    ) from exc
                os.fchmod(destination_fd, 0o600)
                hasher = hashlib.sha256()
                byte_length = 0
                while True:
                    chunk = os.read(source_fd, _READ_CHUNK)
                    if not chunk:
                        break
                    hasher.update(chunk)
                    byte_length += len(chunk)
                    _write_all(destination_fd, chunk)
                self._verify_file_fd(
                    destination_fd,
                    f"store file {filename!r}",
                    expected_length=byte_length,
                )
                return {"sha256": hasher.hexdigest(), "byte_length": byte_length}
            except Exception:
                if destination_fd is not None:
                    os.close(destination_fd)
                    destination_fd = None
                if created:
                    try:
                        os.unlink(filename, dir_fd=parent_fd)
                    except OSError:
                        pass
                raise
            finally:
                if destination_fd is not None:
                    os.close(destination_fd)
                os.close(parent_fd)
        finally:
            os.close(source_fd)
