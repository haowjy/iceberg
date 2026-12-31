"""The Loro CRDT store, with branches, merging and peer sync. Needs the `[loro]` extra."""

from __future__ import annotations

import json
import os
import re
import threading
from abc import abstractmethod
from collections.abc import Iterator, Mapping
from contextlib import AbstractContextManager, contextmanager
from datetime import UTC, datetime
from pathlib import Path
from typing import Any
from uuid import uuid4

try:
    import loro
except ModuleNotFoundError as exc:
    if exc.name == "loro":
        raise ImportError(
            "A .loro store requires the optional [loro] extra: install with pip install 'meridian-iceberg[loro]'"
        ) from exc
    raise

from . import validator
from ._locks import exclusive_file_lock
from ._staging import _failure, _frontier_conflict, _record_map, _stage
from ._store_format import (
    MAP_NAMES,
    V05_COMMITMENT_KEY,
    V05_SCHEMA_VERSION,
    LegacyCommitment,
    Maps,
    _json,
    deserialize_record,
    serialize_record,
    upgrade_v05_maps,
    upgrade_v06_maps,
)
from .ops import WriteOpBatch
from .schema import CommitContext, TransactionValidationResult
from .store import (
    MIGRATE_FLAGS,
    STORE_SCHEMA_VERSION,
    CommitResult,
    MergeResult,
    UnknownBranchError,
    _branch_directory,
    _Reader,
    store_path,
)
from .validator import Pack

BRANCH_ID_RE = re.compile(r"^[a-z0-9][a-z0-9_-]{0,63}$")


def _branch(branch_id: str) -> str:
    if not BRANCH_ID_RE.fullmatch(branch_id):
        raise ValueError(f"Invalid branch ID: {branch_id!r}")
    return branch_id


def format_frontiers(frontiers: loro.Frontiers) -> str:
    # 1.21.3 has no iterator or ID accessor. Verify the entire native representation
    # so a binding change cannot turn a pinned read into an empty checkout.
    value = str(frontiers)
    if not re.fullmatch(r"Frontiers\(\[(?:\d+@\d+(?:, \d+@\d+)*)?\]\)", value):
        raise ValueError(f"Unknown Loro frontier representation: {value}")
    pairs = sorted((int(p), int(c)) for c, p in re.findall(r"(\d+)@(\d+)", value))
    return ",".join(f"{p}:{c}" for p, c in pairs)


def parse_frontiers(frontier: str) -> loro.Frontiers:
    if frontier and not re.fullmatch(r"[0-9]+:[0-9]+(?:,[0-9]+:[0-9]+)*", frontier):
        raise ValueError(f"Invalid frontier: {frontier!r}")
    try:
        ids = [loro.ID(int(p), int(c)) for p, c in re.findall(r"(\d+):(\d+)", frontier)]
    except OverflowError as exc:
        raise ValueError("Frontier out of range") from exc
    if len({i.peer for i in ids}) != len(ids):
        raise ValueError("Duplicate frontier peer")
    return loro.Frontiers.from_ids(ids)


@contextmanager
def decoding(source: str | Path) -> Iterator[None]:
    """Loro reports bytes it cannot decode with a bare `BaseException`, which no caller would catch."""
    try:
        yield
    except BaseException as exc:
        if type(exc) is not BaseException:
            raise
        raise ValueError(f"{source} is not a readable Loro document: {exc}") from exc


def read_meta(path: Path) -> dict[str, Any]:
    """The metadata of a store file of any version."""
    doc = loro.LoroDoc()
    with decoding(path):
        doc.import_(path.read_bytes())
    return doc.get_map("meta").get_value()


def _maps(doc: loro.LoroDoc) -> Maps:
    return {name: doc.get_map(name).get_value() for name in MAP_NAMES}


def _upgrade_doc(doc: loro.LoroDoc, default_commitment: LegacyCommitment | None) -> Maps:
    """Rewrite a v0.5 or v0.6 document as this version. Only v0.5 needs `default_commitment`."""
    before = _maps(doc)
    meta = doc.get_map("meta")
    if meta.get_value()["schema_version"] == V05_SCHEMA_VERSION:
        after = upgrade_v05_maps(before, default_commitment)
        meta.insert(V05_COMMITMENT_KEY, default_commitment)
    else:
        after = upgrade_v06_maps(before)
    meta.insert("schema_version", STORE_SCHEMA_VERSION)
    for name, entries in after.items():
        collection = doc.get_map(name)
        for rid, raw in entries.items():
            if raw != before[name][rid]:
                collection.insert(rid, raw)
    return after


def _now() -> str:
    return datetime.now(UTC).isoformat()


def _new_doc(pack: Pack, project_id: str | None) -> loro.LoroDoc:
    doc = loro.LoroDoc()
    meta = doc.get_map("meta")
    meta.insert("schema_version", STORE_SCHEMA_VERSION)
    meta.insert("project_id", project_id or uuid4().hex)
    meta.insert("pack", pack)
    meta.insert("parent_branch", None)
    meta.insert("fork_frontiers", "")
    meta.insert("merged_from_frontiers", "{}")
    doc.commit()
    return doc


def _registry(main: loro.LoroDoc) -> dict[str, dict[str, Any]]:
    return {_branch(k): json.loads(v) for k, v in main.get_map("branches").get_value().items()}


class _Store(_Reader):
    actor: str

    @abstractmethod
    def _lock(self) -> AbstractContextManager: ...

    @abstractmethod
    def _load(self, branch: str) -> loro.LoroDoc: ...

    @abstractmethod
    def _exists(self, branch: str) -> bool: ...

    @abstractmethod
    def _publish(self, branch: str, doc: loro.LoroDoc) -> str: ...

    def _check_unused(self, branch: str, project_id: str) -> None:
        """Refuse to publish an unregistered branch over a file that may hold someone's work."""

    def _native(self, branch: str, frontier: str) -> str:
        """The Loro frontier behind one this store handed out for `branch`."""
        return frontier

    def _name(self, branch: str, native: str) -> str:
        """The reverse of `_native`."""
        return native

    def _head(self, branch: str, doc: loro.LoroDoc) -> str:
        return self._name(branch, format_frontiers(doc.oplog_frontiers))

    def _at(self, branch: str, doc: loro.LoroDoc, frontier: str) -> loro.LoroDoc:
        native = self._native(branch, frontier)
        ids = parse_frontiers(native)
        if format_frontiers(ids) != native or doc.frontiers_to_vv(ids) is None:
            raise ValueError(f"Unknown frontier on {branch}: {frontier}")
        checkout = doc.fork_at(ids)
        if checkout.get_map("meta").get_value().get("schema_version") in MIGRATE_FLAGS:
            # Compare merge bases in the same schema as the heads without changing
            # any existing frontier. A new branch from here publishes the upgrade.
            _upgrade_doc(checkout, doc.get_map("meta").get_value().get(V05_COMMITMENT_KEY))
        return checkout

    def _read(self, branch: str, frontier: str | None) -> tuple[str, Maps]:
        with self._lock():
            doc = self._load(_branch(branch))
            if frontier is None:
                frontier = self._head(branch, doc)
            else:
                doc = self._at(branch, doc, frontier)
            return frontier, _maps(doc)

    def head_frontier(self, branch_id: str = "main") -> str:
        with self._lock():
            return self._head(branch_id, self._load(_branch(branch_id)))

    def list_branches(self) -> list[dict[str, Any]]:
        with self._lock():
            registry = _registry(self._load("main"))
            local = [dict(registry[b], branch_id=b) for b in sorted(registry) if self._exists(b)]
        main = {"branch_id": "main", "parent_branch": None, "fork_frontiers": "", "status": "active"}
        return [main, *local]

    def create_branch(
        self, branch_id: str, *, from_branch: str = "main", at_frontier: str | None = None
    ) -> str:
        _branch(branch_id)
        _branch(from_branch)
        with self._lock():
            main = self._load("main")
            registry = _registry(main)
            if branch_id == "main" or branch_id in registry:
                raise ValueError(f"Branch already exists: {branch_id}")
            parent = main if from_branch == "main" else self._load(from_branch)
            if at_frontier is None:
                at_frontier = self._head(from_branch, parent)
                child = parent.fork()
            else:
                child = self._at(from_branch, parent, at_frontier)
            meta = child.get_map("meta")
            # An explicit empty checkout predates even the project's initial metadata.
            if not meta.get_value().get("pack"):
                project = main.get_map("meta").get_value()
                for key in ("schema_version", "project_id", "pack"):
                    meta.insert(key, project[key])
            meta.insert("parent_branch", from_branch)
            meta.insert("fork_frontiers", at_frontier)
            meta.insert("merged_from_frontiers", "{}")
            child.get_map("branches").clear()
            child.commit()
            # Publish the child before making it discoverable. A failed registry
            # publication leaves an unregistered file that a retry can replace.
            self._check_unused(branch_id, main.get_map("meta").get_value()["project_id"])
            self._publish(branch_id, child)
            main.get_map("branches").insert(
                branch_id,
                _json(
                    {
                        "parent_branch": from_branch,
                        "fork_frontiers": at_frontier,
                        "status": "active",
                        "created_at": _now(),
                    }
                ),
            )
            main.commit()
            self._publish("main", main)
            return at_frontier

    def _apply(
        self,
        branch: str,
        doc: loro.LoroDoc,
        before: Maps,
        after: Maps,
        ctx: CommitContext,
        op_count: int | None = None,
    ) -> str:
        changed = 0
        for name, entries in after.items():
            collection = doc.get_map(name)
            for rid in before[name].keys() - entries.keys():
                collection.delete(rid)
                changed += 1
            for rid, raw in entries.items():
                if before[name].get(rid) != raw:
                    collection.insert(rid, raw)
                    changed += 1
        doc.set_next_commit_message(
            _json(
                {
                    "actor": self.actor,
                    "max_provenance": ctx.max_provenance,
                    "op_count": changed if op_count is None else op_count,
                    "at": ctx.now_iso or _now(),
                }
            )
        )
        doc.commit()
        return self._publish(branch, doc)

    def commit(
        self,
        batch: WriteOpBatch,
        commit_ctx: CommitContext,
        *,
        source_texts: Mapping[str, str] | None = None,
        dry_run: bool = False,
    ) -> CommitResult:
        branch = _branch(commit_ctx.branch_id)
        with self._lock():
            doc = self._load(branch)
            head = self._head(branch, doc)
            if commit_ctx.expected_frontier not in (None, head):
                return CommitResult(
                    ok=False,
                    branch_id=branch,
                    frontier=head,
                    conflict=True,
                    validation=_frontier_conflict(branch, commit_ctx.expected_frontier, head),
                )
            before = _maps(doc)
            after = {k: v.copy() for k, v in before.items()}
            indices: dict[str, int] = {}
            for index, op in enumerate(batch.ops):
                rec = _stage(op, after, commit_ctx, index)
                if isinstance(rec, TransactionValidationResult):
                    validation = rec
                    break
                if rec.id in indices:
                    validation = _failure(
                        "DUPLICATE_ID",
                        "duplicate-id",
                        rec.id,
                        "Duplicate record ID in batch",
                        f"Merge ops {indices[rec.id]} and {index} into one write of {rec.id}",
                        index,
                    )
                    break
                indices[rec.id] = index
                after[_record_map(rec)][rec.id] = serialize_record(rec)
            else:
                validation = validator.validate_transaction(
                    before,
                    after,
                    commit_ctx,
                    pack=self.pack,
                    source_texts=source_texts,
                    op_indices=indices,
                )
            if validation.ok and not dry_run:
                head = self._apply(branch, doc, before, after, commit_ctx, len(batch.ops))
            return CommitResult(ok=validation.ok, branch_id=branch, frontier=head, validation=validation)

    def merge_branch(
        self,
        source_branch: str,
        *,
        into_branch: str = "main",
        commit_ctx: CommitContext | None = None,
        dry_run: bool = False,
        source_texts: Mapping[str, str] | None = None,
    ) -> MergeResult:
        _branch(source_branch)
        _branch(into_branch)
        ctx = commit_ctx or CommitContext(branch_id=into_branch)
        if ctx.branch_id != into_branch:
            raise ValueError("CommitContext branch must match merge target")
        from ._ancestry import Ancestry  # It imports the frontier functions from here.

        with self._lock():
            main = self._load("main")
            registry = _registry(main)
            cursor = source_branch
            visited = {cursor}
            while cursor in registry:
                cursor = registry[cursor]["parent_branch"]
                if cursor in visited:
                    raise ValueError("Cycle in branch lineage")
                if cursor == into_branch:
                    break
                visited.add(cursor)
            else:
                raise ValueError(f"{into_branch} is not an ancestor of {source_branch}")
            source = self._load(source_branch)
            target = main if into_branch == "main" else self._load(into_branch)
            src_head = self._head(source_branch, source)
            dst_head = self._head(into_branch, target)
            meta = target.get_map("meta")
            merged = json.loads(meta.get_value()["merged_from_frontiers"])
            base, base_maps = Ancestry(self, registry, source_branch).merge_base(
                (source_branch, src_head), (into_branch, dst_head)
            )
            result = MergeResult(
                ok=False,
                source_branch=source_branch,
                target_branch=into_branch,
                source_frontier=src_head,
                target_frontier=dst_head,
                base_frontier=base,
            )
            if ctx.expected_frontier not in (None, dst_head):
                return result.model_copy(
                    update={"validation": _frontier_conflict(into_branch, ctx.expected_frontier, dst_head)}
                )
            before = _maps(target)
            plan = validator.plan_merge(
                base_maps,
                before,
                _maps(source),
                ctx,
                pack=self.pack,
                source_texts=source_texts,
            )
            if plan.ok and not dry_run:
                merged[source_branch] = src_head
                meta.insert("merged_from_frontiers", _json(merged))
                if into_branch == "main":
                    registry[source_branch]["status"] = "merged"
                    target.get_map("branches").insert(source_branch, _json(registry[source_branch]))
                dst_head = self._apply(into_branch, target, before, plan.merged_maps, ctx)
            return result.model_copy(
                update={
                    "ok": plan.ok,
                    "conflicts": plan.conflicts,
                    "validation": plan.validation,
                    "target_frontier": dst_head,
                }
            )

    def export_jsonl(self, branch_id: str = "main", *, as_of_frontier: str | None = None) -> str:
        maps = self.raw_maps(branch_id, as_of_frontier=as_of_frontier)
        return "".join(entries[rid] + "\n" for entries in maps.values() for rid in sorted(entries))

    def export_loro_bytes(self, branch_id: str = "main", *, shallow: bool = False) -> bytes:
        with self._lock():
            doc = self._load(_branch(branch_id))
            mode = (
                loro.ExportMode.ShallowSnapshot(doc.oplog_frontiers) if shallow else loro.ExportMode.Snapshot()
            )
            return doc.export(mode)

    def import_loro_bytes(self, branch_id: str, data: bytes) -> str:
        """Live room replication between trusted peers, which has no author or expected frontier to check.
        A person or agent importing a file goes through `commit_loro_bytes`."""
        with self._lock():
            return self._import(_branch(branch_id), data)

    def commit_loro_bytes(self, data: bytes, commit_ctx: CommitContext) -> CommitResult:
        """Import a file as a write. No rule is checked per record, so only the author may; rule errors
        stay repairable."""
        branch = _branch(commit_ctx.branch_id)
        with self._lock():
            head = self._head(branch, self._load(branch))
            conflict = False
            validation = TransactionValidationResult(ok=True)
            if not commit_ctx.allow_trust_override:
                validation = _failure(
                    "E1_TRUST_VIOLATION",
                    "binary-import-untrusted",
                    branch,
                    "Binary .loro import requires author trust mode (IKB_TRUST_MODE=author)",
                    f"Import into {branch} as JSONL or DSL, or have the author run the import "
                    "with IKB_TRUST_MODE=author",
                )
            elif commit_ctx.expected_frontier not in (None, head):
                conflict = True
                validation = _frontier_conflict(branch, commit_ctx.expected_frontier, head)
            else:
                head = self._import(branch, data)
            return CommitResult(
                ok=validation.ok, branch_id=branch, frontier=head, conflict=conflict, validation=validation
            )

    def _import(self, branch_id: str, data: bytes) -> str:
        before = self._load(branch_id)
        project_id = before.get_map("meta").get_value()["project_id"]
        with decoding("The import"):
            mode = before.decode_import_blob_meta(data, True).mode
        if mode == loro.EncodedBlobMode.ShallowSnapshot:
            raise ValueError("Shallow snapshots are archival only")
        # A concurrent local meta write can win Loro's tie-break. Check
        # independent snapshots before merging, not just the winning value.
        incoming = loro.LoroDoc()
        if not incoming.import_(data).pending and mode == loro.EncodedBlobMode.Snapshot:
            _check_doc(incoming, self.pack, project_id)
        elif incoming.get_map("meta").get_value().get("project_id", project_id) != project_id:
            raise ValueError("Project ID mismatch")
        doc = before.fork()
        if doc.import_(data).pending:
            raise ValueError("Missing dependencies for peer updates")
        _check_doc(doc, self.pack, project_id)
        maps = _maps(doc)
        for name, records in maps.items():
            if set(before.get_map(name).keys()).difference(records):
                raise ValueError("Cannot delete records; reject or supersede them")
            for rid, raw in records.items():
                if deserialize_record(name, raw).id != rid:
                    raise ValueError(f"Record ID mismatch at {name}/{rid}")
        return self._publish(branch_id, doc)


def _check_doc(doc: loro.LoroDoc, pack: Pack, project_id: str | None = None) -> None:
    meta = doc.get_map("meta").get_value()
    if not meta.get("project_id") or (project_id is not None and meta["project_id"] != project_id):
        raise ValueError("Project ID mismatch")
    if (found := meta.get("schema_version")) != STORE_SCHEMA_VERSION:
        hint = (
            f"Run 'iceberg migrate {MIGRATE_FLAGS[found]} OLD.loro NEW.loro'"
            if found in MIGRATE_FLAGS else "Migrate it first"
        )
        raise ValueError(f"Store schema is {found}; this build reads {STORE_SCHEMA_VERSION}. {hint}")
    if doc.is_shallow() or meta.get("pack") != pack:
        raise ValueError(f"Expected a full Iceberg document with pack {pack!r}")


class LoroKBStore(_Store):
    """Each operation imports a fresh full snapshot; no stale state survives a failed publish."""

    def __init__(
        self, path: str | Path, *, pack: Pack = "fiction", project_id: str | None = None, actor: str = "local"
    ) -> None:
        self.path = store_path(path)
        self.pack = pack
        self.actor = actor
        self.path.parent.mkdir(parents=True, exist_ok=True)
        with self._lock():
            if self.path.exists():
                meta = self._load("main").get_map("meta").get_value()
                if project_id is not None and project_id != meta["project_id"]:
                    raise ValueError("Project ID mismatch")
            else:
                self._publish("main", _new_doc(pack, project_id))

    @contextmanager
    def _lock(self) -> Iterator[None]:
        with exclusive_file_lock(f"{self.path}.lock"):
            yield

    def _path(self, branch: str) -> Path:
        if branch == "main":
            return self.path
        return _branch_directory(self.path) / f"{_branch(branch)}.loro"

    def _exists(self, branch: str) -> bool:
        return self._path(branch).is_file()

    def _load(self, branch: str) -> loro.LoroDoc:
        project_id = None
        if branch != "main":
            main = self._load("main")
            if branch not in main.get_map("branches") or not self._exists(branch):
                raise UnknownBranchError(branch, ["main", *(b for b in sorted(_registry(main)) if self._exists(b))])
            project_id = main.get_map("meta").get_value()["project_id"]
        return self._read_file(branch, project_id)

    def _read_file(self, branch: str, project_id: str | None) -> loro.LoroDoc:
        doc = loro.LoroDoc()
        with decoding(self._path(branch)):
            doc.import_(self._path(branch).read_bytes())
        _check_doc(doc, self.pack, project_id)
        return doc

    def _check_unused(self, branch: str, project_id: str) -> None:
        if not self._exists(branch):
            return
        try:
            doc = self._read_file(branch, project_id)
            meta = doc.get_map("meta").get_value()
            if _maps(doc) == _maps(self._at(branch, doc, meta["fork_frontiers"])):
                return
            why = "it holds work this store's main does not list"
        except ValueError as exc:
            why = str(exc)
        path = self._path(branch)
        raise ValueError(f"Creating {branch} would overwrite {path}: {why}. Move it out of {path.parent} first")

    def _publish(self, branch: str, doc: loro.LoroDoc) -> str:
        path = self._path(branch)
        path.parent.mkdir(parents=True, exist_ok=True)
        tmp = Path(f"{path}.tmp.{os.getpid()}.{threading.get_ident()}")
        try:
            with tmp.open("wb") as out:
                out.write(doc.export(loro.ExportMode.Snapshot()))
                out.flush()
                os.fsync(out.fileno())
            os.replace(tmp, path)
        finally:
            tmp.unlink(missing_ok=True)
        return self._head(branch, doc)


class MemoryKBStore(_Store):
    """Index immutable Loro map versions by branch-local ordinal, sharing history on fork."""

    def __init__(self, *, pack: Pack = "fiction", project_id: str | None = None, actor: str = "local") -> None:
        self.pack = pack
        self.actor = actor
        self._mutex = threading.Lock()
        self._docs: dict[str, loro.LoroDoc] = {}
        self._history: dict[str, list[str]] = {"main": []}
        self._publish("main", _new_doc(pack, project_id))

    def _lock(self) -> AbstractContextManager:
        return self._mutex

    def _exists(self, branch: str) -> bool:
        return branch in self._docs

    def _load(self, branch: str) -> loro.LoroDoc:
        if branch not in self._docs:
            raise UnknownBranchError(branch, sorted(self._docs))
        return self._docs[branch]

    def _name(self, branch: str, native: str) -> str:
        return f"0:{self._history[branch].index(native)}"

    def _native(self, branch: str, frontier: str) -> str:
        history = self._history[branch]
        if not re.fullmatch(r"0:(?:0|[1-9][0-9]*)", frontier) or (i := int(frontier[2:])) >= len(history):
            raise ValueError(f"Unknown frontier on {branch}: {frontier}")
        return history[i]

    def _publish(self, branch: str, doc: loro.LoroDoc) -> str:
        if branch not in self._history:
            meta = doc.get_map("meta").get_value()
            fork = int(meta["fork_frontiers"][2:])
            self._history[branch] = self._history[meta["parent_branch"]][: fork + 1]
        history = self._history[branch]
        native = format_frontiers(doc.oplog_frontiers)
        if not history or history[-1] != native:
            history.append(native)
        self._docs[branch] = doc
        return self._head(branch, doc)
