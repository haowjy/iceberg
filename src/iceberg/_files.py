"""Writing several files so that a failure leaves them as they were."""

from __future__ import annotations

import contextlib
import os
import shutil
import tempfile
from collections.abc import Mapping
from pathlib import Path


class ChangedMeanwhileError(ValueError):
    """Something else saved the file first. Nothing was written."""

    def __init__(self, path: Path) -> None:
        super().__init__(f"{path} was saved by something else meanwhile; nothing was written")


class PartialWriteError(ValueError):
    """A failed write changed these files and could not put them back. Maps each to a copy of its old text."""

    def __init__(self, kept: Mapping[Path, Path], cause: BaseException) -> None:
        files = ", ".join(f"{path} (old text in {copy})" for path, copy in kept.items())
        super().__init__(f"The write failed and could not put back {files}: {cause}")


def write_all(files: Mapping[Path, bytes], originals: Mapping[Path, bytes]) -> None:
    """Stage every file beside its target, then swap them in. A failure puts back what was swapped.

    `originals` holds what each file must still contain when it is swapped, and is what is put back.
    """
    temps: list[Path] = []

    def stage(path: Path, data: bytes) -> Path:
        fd, name = tempfile.mkstemp(prefix=f".{path.name[:100]}.", dir=path.parent)
        temps.append(Path(name))
        with os.fdopen(fd, "wb") as out:
            out.write(data)
            out.flush()
            os.fsync(out.fileno())
        if path.exists():
            shutil.copymode(path, name)
        else:
            os.chmod(name, 0o644)
        return temps[-1]

    try:
        staged = {path: stage(path, data) for path, data in files.items()}
        # Staged now, so putting a file back needs no disk space.
        copies = {path: stage(path, data) for path, data in originals.items()}
        swapped: list[Path] = []
        try:
            for path, tmp in staged.items():
                if path in originals and path.read_bytes() != originals[path]:
                    raise ChangedMeanwhileError(path)
                swapped.append(path)
                os.replace(tmp, path)
        except BaseException as exc:
            kept = {p: copies[p] for p in swapped if p in copies and not _put_back(p, copies[p], files[p], originals[p])}
            if not kept:
                raise
            temps = [t for t in temps if t not in kept.values()]
            raise PartialWriteError(kept, exc) from exc
    finally:
        # Whether the files were written is settled by now, so a failure here must not replace that answer.
        for tmp in temps:
            with contextlib.suppress(OSError):
                tmp.unlink(missing_ok=True)


def _put_back(path: Path, copy: Path, new: bytes, old: bytes) -> bool:
    """Whether `path` holds its old text again. An edit made since the swap is left alone."""
    try:
        live = path.read_bytes()
        if live == new:
            os.replace(copy, path)
        return live in (new, old)
    except OSError:
        return False
