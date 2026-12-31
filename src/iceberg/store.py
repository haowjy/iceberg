"""Iceberg v0.7: strict local transactions and live peer synchronization."""

from __future__ import annotations

import json
import os
import re
import shlex
import threading
from abc import ABC, abstractmethod
from collections.abc import Iterator, Mapping
from contextlib import AbstractContextManager, contextmanager
from datetime import UTC, datetime
from pathlib import Path
from typing import Any, NamedTuple, Protocol, Self
from uuid import uuid4

import loro

from . import validator
from ._ancestry import Ancestry
from ._locks import exclusive_file_lock
from ._store_format import (
    MAP_NAMES,
    V05_COMMITMENT_KEY,
    V05_SCHEMA_VERSION,
    V06_SCHEMA_VERSION,
    LegacyCommitment,
    Maps,
    _json,
    deserialize_record,
    format_frontiers,
    parse_frontiers,
    serialize_record,
    upgrade_v05_maps,
    upgrade_v06_maps,
)
from .ids import normalize_id
from .ops import (
    AssertBeliefOp,
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    AssertSignalOp,
    RecordDeliveryOp,
    SetCanonStatusOp,
    SetFormalSpecOp,
    SupersedeOp,
    UpsertNodeOp,
    WriteOp,
    WriteOpBatch,
)
from .redaction import redact_for_rating
from .schema import (
    GROUNDED_PROVENANCE,
    BeliefAssertion,
    CommitContext,
    Constraint,
    DeliveryRecord,
    Diagnostic,
    EdgeAssertion,
    Event,
    MergeConflict,
    QueryContext,
    ReaderAssertion,
    Record,
    SignalAssertion,
    Snapshot,
    Thread,
    TransactionValidationResult,
    _StrictModel,
)
from .validator import Pack

STORE_SCHEMA_VERSION = "0.7.0"
# The `iceberg migrate` option that reads each older format.
MIGRATE_FLAGS = {V05_SCHEMA_VERSION: "--from-v05", V06_SCHEMA_VERSION: "--from-v06"}
BRANCH_ID_RE = re.compile(r"^[a-z0-9][a-z0-9_-]{0,63}$")


def _branch(branch_id: str) -> str:
    if not BRANCH_ID_RE.fullmatch(branch_id):
        raise ValueError(f"Invalid branch ID: {branch_id!r}")
    return branch_id


def _branch_directory(path: Path) -> Path:
    return path.with_name("branches" if path.name == "main.loro" else f"{path.stem}.branches")


class StoreNameError(ValueError):
    def __init__(self, path: Path, advice: str) -> None:
        super().__init__(f"A store file must be named *.loro, not {path.name}. {advice}")
        self.path = path
        self.advice = advice


def store_path(path: str | Path) -> Path:
    """Require `.loro`: a branch folder is named from the stem, so another extension could share it."""
    path = Path(path)
    if path.suffix == ".loro":
        return path
    renamed = path.with_suffix(".loro")
    if not path.is_file():
        raise StoreNameError(path, f"Use {renamed}")
    moves = [(path, renamed)]
    if (branches := _branch_directory(path)) != _branch_directory(renamed) and branches.exists():
        moves.append((branches, _branch_directory(renamed)))
    if any(new.exists() for _, new in moves):
        raise StoreNameError(
            path,
            f"Move {path} to a folder of its own and name it {renamed.name} there; {branches} may hold "
            f"branches of both stores, so copy it along instead of moving it",
        )
    commands = (f"mv {shlex.quote(str(old))} {shlex.quote(str(new))}" for old, new in moves)
    raise StoreNameError(path, f"Rename it: {' && '.join(commands)}")


@contextmanager
def decoding(source: str | Path) -> Iterator[None]:
    """Loro reports bytes it cannot decode with a bare `BaseException`, which no caller would catch."""
    try:
        yield
    except BaseException as exc:
        if type(exc) is not BaseException:
            raise
        raise ValueError(f"{source} is not a readable Loro document: {exc}") from exc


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


class UnknownBranchError(KeyError):
    def __init__(self, branch: str, known: list[str]) -> None:
        super().__init__(f"Unknown branch: {branch}")
        self.branch = branch
        self.known = known


class CommitResult(_StrictModel):
    ok: bool
    branch_id: str
    frontier: str
    validation: TransactionValidationResult
    conflict: bool = False

    @property
    def diagnostics(self) -> tuple[Diagnostic, ...]:
        return self.validation.all_diagnostics

    @property
    def pre_existing_errors(self) -> tuple[Diagnostic, ...]:
        return self.validation.pre_existing_errors


class MergeResult(_StrictModel):
    ok: bool
    source_branch: str
    target_branch: str
    base_frontier: str
    source_frontier: str
    target_frontier: str
    conflicts: tuple[MergeConflict, ...] = ()
    validation: TransactionValidationResult | None = None


class KBStore(Protocol):
    pack: Pack

    def head_frontier(self, branch_id: str = "main") -> str: ...
    def list_branches(self) -> list[dict[str, Any]]: ...
    def create_branch(
        self, branch_id: str, *, from_branch: str = "main", at_frontier: str | None = None
    ) -> str: ...
    def raw_maps(self, branch_id: str = "main", *, as_of_frontier: str | None = None) -> Maps: ...
    def snapshot(self, query: QueryContext | None = None) -> Snapshot: ...
    def dated_snapshot(self, query: QueryContext | None = None) -> tuple[Snapshot, dict[str, Floors]]: ...
    def commit(
        self,
        batch: WriteOpBatch,
        commit_ctx: CommitContext,
        *,
        source_texts: Mapping[str, str] | None = None,
        dry_run: bool = False,
    ) -> CommitResult: ...
    def merge_branch(
        self,
        source_branch: str,
        *,
        into_branch: str = "main",
        commit_ctx: CommitContext | None = None,
        dry_run: bool = False,
        source_texts: Mapping[str, str] | None = None,
    ) -> MergeResult: ...
    def export_jsonl(self, branch_id: str = "main", *, as_of_frontier: str | None = None) -> str: ...
    def export_loro_bytes(self, branch_id: str = "main", *, shallow: bool = False) -> bytes: ...
    def import_loro_bytes(self, branch_id: str, data: bytes) -> str: ...
    def commit_loro_bytes(self, data: bytes, commit_ctx: CommitContext) -> CommitResult: ...
    def close(self) -> None: ...
    def __enter__(self) -> Self: ...
    def __exit__(self, *args: object) -> None: ...


def _record_map(rec: Record) -> str:
    match rec:
        case EdgeAssertion():
            return "edges"
        case DeliveryRecord():
            return "deliveries"
        case BeliefAssertion():
            return "beliefs"
        case ReaderAssertion():
            return "reader"
        case SignalAssertion():
            return "signals"
        case _:
            return "nodes"


def _lookup(maps: Maps, rid: str) -> Record | None:
    for name, records in maps.items():
        if rid in records:
            return deserialize_record(name, records[rid])
    return None


def _failure(
    rule: str,
    code: str,
    rid: str,
    message: str,
    advice: str,
    index: int | None = None,
    field: str | None = None,
) -> TransactionValidationResult:
    error = Diagnostic(
        rule_id=rule,
        code=code,
        severity="error",
        subject_id=rid,
        op_index=index,
        field=field,
        message=message,
        advice=advice,
    )
    return TransactionValidationResult(ok=False, new_errors=(error,), all_diagnostics=(error,))


def _frontier_conflict(branch: str, expected: str | None, head: str) -> TransactionValidationResult:
    return _failure(
        "FRONTIER_CONFLICT",
        "frontier-conflict",
        branch,
        "Branch head changed",
        f"Read {branch} again at {head!r} and rebuild the write, which was based on {expected!r}",
        field="expected_frontier",
    )


def _stage_constraint(
    rec: Constraint, prev: Record | None, ctx: CommitContext, index: int
) -> Record | TransactionValidationResult:
    """Carry over what an author confirmed, unless this write may and does change it."""
    old = prev if isinstance(prev, Constraint) else None
    spec = None if old is None else old.formal_spec
    if rec.formal_spec is not None and rec.formal_spec != spec:
        return _failure(
            "E1_TRUST_VIOLATION",
            "author-only-field-changed",
            rec.id,
            "Use SetFormalSpecOp to change formal_spec",
            f"Leave formal_spec out of the upsert of {rec.id}, and have the author use set_formal_spec",
            index,
            "formal_spec",
        )
    locks = {} if old is None else old.locked_hashes
    if ctx.allow_trust_override:
        # A write that never mentioned the hashes (DSL, a model's batch) is no request to clear them.
        if "locked_hashes" in rec.model_fields_set:
            locks = rec.locked_hashes
    elif rec.locked_hashes and rec.locked_hashes != locks:
        return _failure(
            "E1_TRUST_VIOLATION",
            "author-only-field-changed",
            rec.id,
            "Changing locked_hashes requires author permission",
            f"Leave locked_hashes out of the upsert of {rec.id}, and have the author confirm the text",
            index,
            "locked_hashes",
        )
    return rec.model_copy(update={"formal_spec": spec, "locked_hashes": locks})


def _stage(op: WriteOp, maps: Maps, ctx: CommitContext, index: int) -> Record | TransactionValidationResult:
    match op:
        case UpsertNodeOp(node=rec):
            if isinstance(rec, Constraint):
                return _stage_constraint(rec, _lookup(maps, rec.id), ctx, index)
            return rec
        case (
            AssertEdgeOp(edge=rec)
            | RecordDeliveryOp(delivery=rec)
            | AssertBeliefOp(belief=rec)
            | AssertReaderKnowledgeOp(assertion=rec)
            | AssertSignalOp(signal=rec)
        ):
            return rec

    target = _lookup(maps, op.target_id)
    if target is None:
        return _failure(
            "R1_DANGLING_REF",
            "ref-missing",
            op.target_id,
            "Target does not exist",
            f"Create {op.target_id} first, or correct target_id on the {op.op} op",
            index,
            "target_id",
        )
    if isinstance(op, SupersedeOp):
        return op.replacement.model_copy(update={"supersedes": target.id})
    if isinstance(op, SetFormalSpecOp):
        if not ctx.allow_formal_spec_write:
            return _failure(
                "E1_TRUST_VIOLATION",
                "author-only-field-changed",
                target.id,
                "Formal spec write not authorized",
                f"Have the author commit the formal_spec of {target.id} with allow_formal_spec_write",
                index,
                "formal_spec",
            )
        if not isinstance(target, Constraint):
            return _failure(
                "R1_DANGLING_REF",
                "ref-wrong-kind",
                target.id,
                "Target must be a Constraint",
                f"Point target_id on the set_formal_spec op at a Constraint instead of {target.id}",
                index,
                "target_id",
            )
        return target.model_copy(update={"formal_spec": op.formal_spec})
    assert isinstance(op, SetCanonStatusOp)
    provenance = op.provenance
    if target.provenance == "from_memory" and provenance not in GROUNDED_PROVENANCE:
        provenance = "from_memory"
    if provenance == "from_memory" and op.canon_status == "committed":
        advice = (
            f"Set provenance on the set_canon_status op for {target.id} to text_explicit or author_stated"
            if ctx.max_provenance in GROUNDED_PROVENANCE
            else f"Leave {target.id} as tentative until the text or the author confirms it"
        )
        return _failure(
            "E1_TRUST_VIOLATION",
            "memory-committed",
            target.id,
            "Committing memory requires grounded provenance",
            advice,
            index,
            "provenance",
        )
    reason = target.disposition_reason
    if op.reason is not None:
        reason = op.reason
    elif op.canon_status != target.canon_status and op.canon_status not in ("shelved", "rejected"):
        reason = ""
    return target.model_copy(
        update={"canon_status": op.canon_status, "provenance": provenance, "disposition_reason": reason}
    )


def _rests_on(rec: Record) -> tuple[str | None, ...]:
    """What must have happened before this record can hold."""
    match rec:
        case Thread():
            return (rec.setup_event_id,)
        case DeliveryRecord():
            return (rec.event_id,)
        case BeliefAssertion():
            return (rec.source_event, rec.delivery_id, rec.target if rec.acquisition == "observed" else None)
        case _:
            return ()


def _floor(
    rec: Record, records: Mapping[str, Record], own: tuple[str, ...], above: frozenset[str] = frozenset()
) -> int | None:
    if rec.id in above:
        return None
    above |= {rec.id}
    bounds = [getattr(rec, name, None) for name in own]
    bounds += [_floor(records[x], records, own, above) for x in _rests_on(rec) if x in records]
    return max((b for b in bounds if b is not None), default=None)


def page_floor(rec: Record, records: Mapping[str, Record]) -> int | None:
    """The first page the record can be known on: the latest of its own dates and those of what it rests on.

    `records` must hold superseded ones too, since evidence for a memory may have been replaced.
    """
    return _floor(rec, records, ("valid_from_page", "t_page", "revealed_at_page"))


def story_floor(rec: Record, records: Mapping[str, Record]) -> int | None:
    """`page_floor` on the story clock."""
    return _floor(rec, records, ("valid_from_story", "t_story"))


class Floors(NamedTuple):
    page: int | None
    story: int | None


def _snapshot(frontier: str, maps: Maps, q: QueryContext) -> tuple[Snapshot, dict[str, Floors]]:
    records = {
        rid: deserialize_record(name, raw) for name, entries in maps.items() for rid, raw in entries.items()
    }
    statuses = {"committed"}
    if q.include_hypothetical:
        statuses.add("hypothetical")
    if q.include_tentative:
        statuses.add("tentative")
    hidden = (
        set()
        if q.include_superseded
        else {r.supersedes for r in records.values() if r.canon_status in statuses}
    )
    # Added after `hidden`: a replacement that was set aside hides nothing.
    if q.include_shelved:
        statuses.add("shelved")
    if q.include_rejected:
        statuses.add("rejected")

    floors: dict[str, Floors] = {}

    def unplaced(r: Record | None) -> bool:
        """A page cutoff cannot tell whether something with no page has happened yet."""
        return (
            isinstance(r, (Event, ReaderAssertion, SignalAssertion))
            and q.as_of_page is not None
            and not q.include_undated_reveals
            and page_floor(r, records) is None
        )

    def visible(r: Record) -> bool:
        if r.id in hidden or r.canon_status not in statuses:
            return False
        at = floors[r.id] = Floors(page_floor(r, records), story_floor(r, records))
        if q.as_of_page is not None and at.page is not None and at.page > q.as_of_page:
            return False
        if q.as_of_story is not None and at.story is not None and at.story > q.as_of_story:
            return False
        if unplaced(r) or (q.as_of_page is not None and isinstance(r, ReaderAssertion) and r.exposure == "withheld"):
            return False
        if (
            q.as_of_story is not None
            and r.valid_until_story is not None
            and q.as_of_story >= r.valid_until_story
        ):
            return False
        if q.as_of_page is not None and r.valid_until_page is not None and q.as_of_page >= r.valid_until_page:
            return False
        # A planned Thread may still wait for its setup to be placed; evidence may not.
        if not isinstance(r, Thread) and any(unplaced(records.get(x)) for x in _rests_on(r)):
            return False
        if isinstance(r, BeliefAssertion) and r.delivery_id is not None and (q.as_of_story, q.as_of_page) != (None, None):
            delivery = records.get(r.delivery_id)
            return isinstance(delivery, DeliveryRecord) and visible(delivery)
        return True

    def shown(r: Record) -> Record:
        return r if q.max_content_rating is None else redact_for_rating(r, q.max_content_rating)

    fields = {
        name: {rid: shown(records[rid]) for rid in sorted(entries) if visible(records[rid])}
        for name, entries in maps.items()
    }
    fields["reader_assertions"] = fields.pop("reader")
    return Snapshot(branch_id=q.branch_id, frontier=frontier, **fields), floors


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


class _Store(ABC):
    pack: Pack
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

    def raw_maps(self, branch_id: str = "main", *, as_of_frontier: str | None = None) -> Maps:
        return self._read(branch_id, as_of_frontier)[1]

    def snapshot(self, query: QueryContext | None = None) -> Snapshot:
        return self.dated_snapshot(query)[0]

    def dated_snapshot(self, query: QueryContext | None = None) -> tuple[Snapshot, dict[str, Floors]]:
        """A snapshot, and when each of its records can first be known. The dates may come from records it leaves out."""
        q = query or QueryContext()
        return _snapshot(*self._read(q.branch_id, q.as_of_frontier), q)

    def get_record(self, record_id: str, query: QueryContext | None = None) -> Record | None:
        rid = normalize_id(record_id)
        snap = self.snapshot(query)
        for collection in (
            snap.nodes,
            snap.edges,
            snap.deliveries,
            snap.beliefs,
            snap.reader_assertions,
            snap.signals,
        ):
            if rid in collection:
                return collection[rid]
        return None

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

    def close(self) -> None:
        """No persistent file handles."""

    def __enter__(self) -> Self:
        return self

    def __exit__(self, *args: object) -> None:
        self.close()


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
