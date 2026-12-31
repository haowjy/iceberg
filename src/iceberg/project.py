"""A plain-text project: where its folder is, what `iceberg.toml` says, and what git last committed of it."""

from __future__ import annotations

import os
import subprocess
import tomllib
from collections.abc import Sequence
from fnmatch import fnmatchcase
from pathlib import Path, PurePosixPath
from typing import NamedTuple

from pydantic import BaseModel, ConfigDict, ValidationError

from .validator import Pack

CONFIG_NAME = "iceberg.toml"


class ProjectConfig(BaseModel):
    """`story_dirs` hold the chapters to track; `exclude` lists folders, files or globs to leave out."""

    model_config = ConfigDict(frozen=True, extra="forbid")

    pack: Pack = "fiction"
    story_dirs: tuple[str, ...] = ()
    exclude: tuple[str, ...] = ()


def load_config(root: Path) -> ProjectConfig:
    from .errors import IcebergServiceError, invalid  # It imports `store`, which imports this module.

    if (root / CONFIG_NAME).is_symlink():
        raise IcebergServiceError(f"{root / CONFIG_NAME} is a link", advice="Use a regular project file")
    try:
        return ProjectConfig.model_validate(tomllib.loads((root / CONFIG_NAME).read_text(encoding="utf-8")))
    except FileNotFoundError:
        return ProjectConfig()
    except ValidationError as exc:
        raise invalid(CONFIG_NAME, exc) from exc
    except ValueError as exc:
        raise IcebergServiceError(f"Cannot read {root / CONFIG_NAME}: {exc}", advice=f"Correct {CONFIG_NAME}") from exc


def is_root(folder: Path) -> bool:
    config = folder / CONFIG_NAME
    return (not config.is_symlink() and config.is_file()) or (folder / ".git").exists()


def find_root(start: Path) -> Path | None:
    """The nearest folder, from `start` up, that has an `iceberg.toml` or is a git checkout."""
    start = start.resolve()
    return next((d for d in (start, *start.parents) if is_root(d)), None)


def in_folder(doc: str, folders: Sequence[str]) -> bool:
    return any(doc.startswith(f"{PurePosixPath(folder)}/") or str(PurePosixPath(folder)) == "." for folder in folders)


def is_excluded(doc: str, config: ProjectConfig) -> bool:
    if not config.exclude:
        return False
    names = [doc, *(f"{parent}/" for parent in PurePosixPath(doc).parents if parent.parts)]
    return in_folder(doc, config.exclude) or any(fnmatchcase(name, pattern) for name in names for pattern in config.exclude)


def is_kb_file(doc: str, config: ProjectConfig) -> bool:
    path = PurePosixPath(doc)
    return (
        path.suffix.lower() in (".ikb", ".md")
        and not any(part.startswith(".") for part in path.parts)
        and not is_excluded(doc, config)
    )


def in_project(root: Path, doc: str, config: ProjectConfig) -> bool:
    return not is_excluded(doc, config) and not any(is_root(root / d) for d in Path(doc).parents if d.parts)


class GitRefError(ValueError):
    """The named revision cannot be read."""


class Revision(NamedTuple):
    ref: str
    commit: str
    files: list[tuple[str, bytes]]


def _git(root: Path, *args: str, stdin: bytes | None = None) -> bytes | None:
    # A git hook sets these for the repository it runs in, with paths that hold only from its top folder.
    local = {
        "GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_SHALLOW_FILE", "GIT_GRAFT_FILE", "GIT_QUARANTINE_PATH",
    }
    env = {k: v for k, v in os.environ.items() if k not in local}
    try:
        done = subprocess.run(["git", "-C", str(root), *args], input=stdin, capture_output=True, check=False, env=env)
    except OSError:
        return None
    return done.stdout if done.returncode == 0 else None


def read_revision(root: Path, config: ProjectConfig, ref: str | None = None) -> Revision | None:
    """The project's files as of `ref`, read from git's objects without touching the checkout.

    Without `ref`: `HEAD`, or None when there is no commit to read.
    """
    name = ref or "HEAD"
    commit = _git(root, "rev-parse", "--verify", "--quiet", "--end-of-options", f"{name}^{{commit}}")
    if commit is None:
        if ref is None:
            return None
        raise GitRefError(f"git has no commit {ref!r} for {root}")
    commit_id = commit.decode().strip()
    # `ls-tree` lists the current folder only, with paths relative to it.
    listing = _git(root, "ls-tree", "-r", "-z", commit_id)
    if listing is None:
        raise GitRefError(f"git cannot list {name} in {root}")
    entries = []
    for entry in filter(None, listing.split(b"\0")):
        info, _, path = entry.partition(b"\t")
        mode, kind, oid = info.split()
        if kind == b"blob" and mode != b"120000":
            entries.append((os.fsdecode(path), oid))
    # A folder with an `iceberg.toml` of its own is another project, here as on disk.
    others = [doc.removesuffix(f"/{CONFIG_NAME}") for doc, _ in entries if doc.endswith(f"/{CONFIG_NAME}")]
    wanted = [(doc, oid) for doc, oid in entries if is_kb_file(doc, config) and not in_folder(doc, others)]
    blobs = _git(root, "cat-file", "--batch", stdin=b"".join(oid + b"\n" for _, oid in wanted))
    if blobs is None:
        raise GitRefError(f"git cannot read {name} in {root}")
    files, at = [], 0
    for doc, _ in wanted:
        end = blobs.index(b"\n", at)
        size = int(blobs[at:end].split()[-1])
        files.append((doc, blobs[end + 1 : end + 1 + size]))
        at = end + 1 + size + 1
    return Revision(name, commit_id, files)
