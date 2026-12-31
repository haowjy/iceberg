"""Cross-platform advisory file and directory locks (POSIX fcntl / Windows msvcrt)."""

from __future__ import annotations

import os
import sys
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path


@contextmanager
def exclusive_file_lock(path: str | Path) -> Iterator[None]:
    """Acquire an exclusive advisory lock on `path`."""
    if sys.platform == "win32":
        import msvcrt

        with open(path, "a+b") as lock:
            lock.seek(0, os.SEEK_END)
            if lock.tell() == 0:
                lock.write(b"\0")
                lock.flush()
            lock.seek(0)
            msvcrt.locking(lock.fileno(), msvcrt.LK_LOCK, 1)
            try:
                yield
            finally:
                lock.seek(0)
                msvcrt.locking(lock.fileno(), msvcrt.LK_UNLCK, 1)
    else:
        import fcntl

        with open(path, "a+b") as lock:
            fcntl.flock(lock.fileno(), fcntl.LOCK_EX)
            yield


@contextmanager
def exclusive_dir_lock(folder: Path) -> Iterator[None]:
    """Acquire an exclusive advisory lock covering writers to `folder`.

    On POSIX, locks the directory fd itself so no lockfile lands in a manuscript folder.
    On Windows, where directory fds cannot be opened/locked, locks a hidden `.iceberg.lock`
    file inside `folder` (ignored by hidden-path prose scanning).
    """
    if sys.platform == "win32":
        with exclusive_file_lock(folder / ".iceberg.lock"):
            yield
        return
    import fcntl

    fd = os.open(folder, os.O_RDONLY)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX)
        yield
    finally:
        os.close(fd)
