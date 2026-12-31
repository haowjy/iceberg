"""What a knowledge base can do, and the stores that need no database: records in memory or in text files."""

from __future__ import annotations

import hashlib
import json
import os
import shlex
from abc import ABC, abstractmethod
from collections.abc import Iterable, Iterator, Mapping
from pathlib import Path
from typing import Any, NamedTuple, Protocol, Self

from pydantic import ValidationError

from ._store_format import (
    MAP_NAMES,
    V05_SCHEMA_VERSION,
    V06_SCHEMA_VERSION,
    Maps,
    _json,
    deserialize_record,
)
from ._store_format import serialize_record as serialize_record
from .dsl import parse_dsl_files
from .ids import normalize_id
from .ops import WriteOpBatch
from .project import ProjectConfig, is_excluded, is_kb_file, is_root, load_config
from .redaction import redact_for_rating
from .schema import (
    AllowDirective,
    BeliefAssertion,
    CommitContext,
    DeliveryRecord,
    Diagnostic,
    DSLParseResult,
    Event,
    MergeConflict,
    ParseDiagnostic,
    QueryContext,
    ReaderAssertion,
    Record,
    ReviewedAtDirective,
    SignalAssertion,
    Snapshot,
    SourceLocation,
    Thread,
    TransactionValidationResult,
    _StrictModel,
)
from .validator import Pack

STORE_SCHEMA_VERSION = "0.7.0"
# The `iceberg migrate` option that reads each older format.
MIGRATE_FLAGS = {V05_SCHEMA_VERSION: "--from-v05", V06_SCHEMA_VERSION: "--from-v06"}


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


class KBReader(Protocol):
    """What every view, slice and check reads. A store with no branches has only `main`."""

    pack: Pack

    def head_frontier(self, branch_id: str = "main") -> str: ...
    def raw_maps(self, branch_id: str = "main", *, as_of_frontier: str | None = None) -> Maps: ...
    def snapshot(self, query: QueryContext | None = None) -> Snapshot: ...
    def dated_snapshot(self, query: QueryContext | None = None) -> tuple[Snapshot, dict[str, Floors]]: ...
    def close(self) -> None: ...
    def __enter__(self) -> Self: ...
    def __exit__(self, *args: object) -> None: ...


class KBWriter(KBReader, Protocol):
    def commit(
        self,
        batch: WriteOpBatch,
        commit_ctx: CommitContext,
        *,
        source_texts: Mapping[str, str] | None = None,
        dry_run: bool = False,
    ) -> CommitResult: ...


class BranchingStore(KBWriter, Protocol):
    def list_branches(self) -> list[dict[str, Any]]: ...
    def create_branch(
        self, branch_id: str, *, from_branch: str = "main", at_frontier: str | None = None
    ) -> str: ...
    def merge_branch(
        self,
        source_branch: str,
        *,
        into_branch: str = "main",
        commit_ctx: CommitContext | None = None,
        dry_run: bool = False,
        source_texts: Mapping[str, str] | None = None,
    ) -> MergeResult: ...


class KBStore(BranchingStore, Protocol):
    """The whole surface of a `.loro` store."""

    def export_jsonl(self, branch_id: str = "main", *, as_of_frontier: str | None = None) -> str: ...
    def export_loro_bytes(self, branch_id: str = "main", *, shallow: bool = False) -> bytes: ...
    def import_loro_bytes(self, branch_id: str, data: bytes) -> str: ...
    def commit_loro_bytes(self, data: bytes, commit_ctx: CommitContext) -> CommitResult: ...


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


class _Reader(ABC):
    """Every read, from one `_read` of a branch."""

    pack: Pack

    @abstractmethod
    def head_frontier(self, branch_id: str = "main") -> str: ...

    @abstractmethod
    def _read(self, branch: str, frontier: str | None) -> tuple[str, Maps]:
        """The records at `frontier`, or at the head, and which frontier that is."""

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

    def close(self) -> None:
        """No store holds a file open."""

    def __enter__(self) -> Self:
        return self

    def __exit__(self, *args: object) -> None:
        self.close()


class MapStore(_Reader):
    """Read-only records in memory. The frontier is a hash of what they say, so the same records share one."""

    def __init__(self, maps: Mapping[str, Mapping[str, str]], *, pack: Pack = "fiction") -> None:
        if unknown := maps.keys() - set(MAP_NAMES):
            raise ValueError(f"Unknown map: {min(unknown)}")
        self.pack = pack
        self._maps: Maps = {name: dict(maps.get(name, {})) for name in MAP_NAMES}
        content = {name: {rid: json.loads(raw) for rid, raw in m.items()} for name, m in self._maps.items()}
        self._frontier = hashlib.sha256(_json(content).encode()).hexdigest()[:16]

    def head_frontier(self, branch_id: str = "main") -> str:
        return self._read(branch_id, None)[0]

    def _read(self, branch: str, frontier: str | None) -> tuple[str, Maps]:
        if branch != "main":
            raise UnknownBranchError(branch, ["main"])
        if frontier not in (None, self._frontier):
            raise ValueError(f"Unknown frontier on {branch}: {frontier}")
        return self._frontier, {name: dict(entries) for name, entries in self._maps.items()}


class TextKBStore(MapStore):
    """The records in the `*.ikb` files and fenced `ikb` blocks of `.md` files under a folder, read once.

    A line that cannot be read is in `parse_errors` and nowhere else, so a caller must look there before it
    trusts what the store holds. Paths are relative to `root`; hidden folders, links out of it and
    folders that are projects of their own are skipped.
    `config` is what `iceberg.toml` in the folder says.
    """

    def __init__(self, root: str | Path, *, pack: Pack | None = None) -> None:
        self.root = Path(root).resolve()
        if not self.root.is_dir():
            raise NotADirectoryError(f"Not a folder: {root}")
        self.config = load_config(self.root)
        found = list(_text_files(self.root, self.config))
        self.files: tuple[str, ...] = tuple(doc for doc, _ in found)
        parsed, errors = parse_text_files(found)
        maps, invalid = _drop_invalid(parsed)
        self.locations: dict[str, SourceLocation] = {
            rid: at for rid, at in parsed.locations.items() if any(rid in entries for entries in maps.values())
        }
        self.stamps: tuple[ReviewedAtDirective, ...] = parsed.stamps
        self.allows: tuple[AllowDirective, ...] = parsed.allows
        self.parse_errors: tuple[ParseDiagnostic, ...] = tuple(
            sorted([*errors, *parsed.errors, *invalid], key=lambda e: (e.file, e.line))
        )
        super().__init__(maps, pack=pack or self.config.pack)


def _record_invalid(at: SourceLocation, message: str, advice: str) -> ParseDiagnostic:
    return ParseDiagnostic(
        file=at.file, line=at.line, rule_id="R1_DANGLING_REF", code="record-invalid", message=message, advice=advice
    )


def _text_files(root: Path, config: ProjectConfig) -> Iterator[tuple[str, bytes]]:
    def unreadable(error: OSError) -> None:
        raise error

    for folder, folders, names in os.walk(root, onerror=unreadable):
        inside = Path(folder).relative_to(root)
        folders[:] = sorted(
            name for name in folders
            if not name.startswith(".")
            and not is_excluded(f"{(inside / name).as_posix()}/", config)
            and not is_root(Path(folder, name))
        )
        for name in sorted(names):
            path = Path(folder, name)
            doc = (inside / name).as_posix()
            if is_kb_file(doc, config) and not path.is_symlink() and path.is_file():
                yield doc, path.read_bytes()


def parse_text_files(files: Iterable[tuple[str, bytes]]) -> tuple[DSLParseResult, list[ParseDiagnostic]]:
    """Parse files as they are on disk, and say which ones are not text."""
    texts: list[tuple[str, str]] = []
    errors: list[ParseDiagnostic] = []
    for doc, raw in files:
        if not doc.lower().endswith(".ikb") and b"ikb" not in raw:
            continue
        try:
            doc.encode("utf-8")
        except UnicodeEncodeError:
            at = SourceLocation(file=ascii(doc), line=1)
            errors.append(_record_invalid(at, "not a UTF-8 file name", "Rename the file using UTF-8"))
            continue
        try:
            texts.append((doc, raw.decode("utf-8")))
        except UnicodeDecodeError as exc:
            at = SourceLocation(file=doc, line=raw.count(b"\n", 0, exc.start) + 1)
            errors.append(_record_invalid(at, "not UTF-8 text", f"Save {doc} as UTF-8"))
    return parse_dsl_files(texts), errors


def _drop_invalid(parsed: DSLParseResult) -> tuple[Maps, list[ParseDiagnostic]]:
    """Leave out records the models refuse, which no read could load."""
    from .errors import invalid  # It imports this module.

    maps: Maps = {name: {} for name in MAP_NAMES}
    errors: list[ParseDiagnostic] = []
    for name, entries in parsed.maps.items():
        for rid, raw in entries.items():
            try:
                deserialize_record(name, raw)
            except ValidationError as exc:
                problem = invalid(f"record {rid}", exc)
                errors.append(_record_invalid(parsed.locations[rid], str(problem), problem.advice or ""))
            else:
                maps[name][rid] = raw
    return maps, errors


# These need the `[loro]` extra.
_LORO_EXPORTS = {"LoroKBStore", "MemoryKBStore", "decoding", "format_frontiers", "parse_frontiers"}


def __getattr__(name: str) -> Any:
    if name not in _LORO_EXPORTS:
        raise AttributeError(f"module {__name__!r} has no attribute {name!r}")
    from . import store_loro

    return getattr(store_loro, name)
