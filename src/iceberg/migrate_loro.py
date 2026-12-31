"""Upgrade a closed v0.5 or v0.6 Loro project to v0.7 without replaying its history."""

from __future__ import annotations

import os
from collections.abc import Iterator
from pathlib import Path
from tempfile import TemporaryDirectory

from ._store_format import LegacyCommitment
from .errors import IcebergServiceError
from .schema import ValidationResult
from .store import MIGRATE_FLAGS, _branch_directory, store_path
from .store_loro import _registry, _upgrade_doc, decoding, loro
from .validator import validate_raw_maps


def _load(path: Path, version: str, *, branch: str | None = None) -> loro.LoroDoc:
    if not path.is_file():
        if branch is not None:
            raise IcebergServiceError(
                f"Missing branch file for registered branch {branch!r}: {path}",
                advice=f"Restore {path} from the source project before migrating",
            )
        raise IcebergServiceError(
            f"Source project not found: {path}",
            advice=f"Pass the path to an existing v{version} .loro file",
        )
    doc = loro.LoroDoc()
    with decoding(path):
        pending = doc.import_(path.read_bytes()).pending
    if pending or doc.is_shallow():
        raise ValueError(f"Expected a full Loro document: {path}")
    if (found := doc.get_map("meta").get_value().get("schema_version")) != version:
        raise IcebergServiceError(
            f"Expected a v{version} Iceberg project: {path} is {found}",
            advice=f"Use {MIGRATE_FLAGS[found]} for it" if found in MIGRATE_FLAGS else "Pass a v0.5 or v0.6 project",
        )
    return doc


def _documents(source: Path, version: str) -> Iterator[tuple[str, loro.LoroDoc]]:
    main = _load(source, version)
    meta = main.get_map("meta").get_value()
    if not meta.get("project_id") or meta.get("pack") not in ("core", "fiction"):
        raise ValueError(f"Missing project ID or invalid pack: {source}")
    registry = _registry(main)
    yield "main", main
    for branch in sorted(registry):
        path = _branch_directory(source) / f"{branch}.loro"
        child = _load(path, version, branch=branch)
        child_meta = child.get_map("meta").get_value()
        if any(child_meta.get(k) != meta[k] for k in ("project_id", "pack")):
            raise ValueError(f"Branch belongs to a different project or pack: {path}")
        yield branch, child


def migrate_loro(
    source: Path, destination: Path, *, version: str, default_commitment: LegacyCommitment = "promised"
) -> dict[str, ValidationResult]:
    """Copy a quiescent project of store schema `version` to a fresh path.

    Rule findings are reported without rejecting the copy. `default_commitment` is for v0.5, which had none.
    """
    if default_commitment not in ("promised", "ambient"):
        raise ValueError("Default commitment must be promised or ambient")
    branch_dir = _branch_directory(store_path(destination))
    if os.path.lexists(destination) or os.path.lexists(branch_dir):
        raise FileExistsError("Use a fresh destination for the migrated project")
    destination.parent.mkdir(parents=True, exist_ok=True)
    results = {}
    with TemporaryDirectory(dir=destination.parent) as tmp:
        staged_main = Path(tmp) / destination.name
        staged_branches = _branch_directory(staged_main)
        for branch, doc in _documents(source, version):
            maps = _upgrade_doc(doc, default_commitment)
            pack = doc.get_map("meta").get_value()["pack"]
            result = validate_raw_maps(maps, pack=pack)
            for diagnostic in result.errors:
                if diagnostic.code == "record-invalid":
                    raise ValueError(f"Cannot represent {branch}/{diagnostic.subject_id}: {diagnostic.message}")
            results[branch] = result
            doc.set_next_commit_message('{"actor":"migrate_loro"}')
            doc.commit()
            if branch == "main":
                staged_main.write_bytes(doc.export(loro.ExportMode.Snapshot()))
            else:
                staged_branches.mkdir(exist_ok=True)
                (staged_branches / f"{branch}.loro").write_bytes(doc.export(loro.ExportMode.Snapshot()))

        # Publish the registry last, without ever replacing an existing main file.
        has_branches = staged_branches.exists()
        if has_branches:
            staged_branches.rename(branch_dir)
        try:
            os.link(staged_main, destination)
        except BaseException:
            if has_branches:
                branch_dir.rename(staged_branches)
            raise
    return results
