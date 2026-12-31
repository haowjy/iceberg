"""What only a plain-text project does: check it against git and its chapters, stamp, format, and export into one."""

from __future__ import annotations

import json
from collections.abc import Iterable, Mapping, Sequence
from pathlib import Path
from typing import Any

import iceberg_core

from .. import drift, spans, validator
from .._files import ChangedMeanwhileError, PartialWriteError, write_all
from .._locks import exclusive_dir_lock
from .._store_format import MAP_NAMES, deserialize_record, serialize_record
from ..dsl import parse_dsl_files, render_fields, render_record
from ..errors import IcebergServiceError, IcebergValidationError
from ..project import CONFIG_NAME, GitRefError, in_project, is_kb_file, read_revision
from ..schema import Diagnostic, ParseDiagnostic, SourceLocation
from ..store import TextKBStore, parse_text_files
from ..validator import Pack
from ._common import build_commit_context, open_project, open_store, refuse_unread

_WORLD_FILE = "world.ikb"


def _row(d: Diagnostic | ParseDiagnostic, at: SourceLocation | None) -> dict[str, Any]:
    where = {"file": at and at.file, "line": at and at.line}
    if isinstance(d, ParseDiagnostic):
        return {"advice": d.advice, **where, "severity": "error", "subject_id": None, **d.model_dump(mode="json")}
    return {"advice": d.advice, **where, **d.model_dump(mode="json")}


def _in_order(rows: Iterable[dict[str, Any]]) -> list[dict[str, Any]]:
    return sorted(rows, key=lambda r: (r["severity"] != "error", r["file"] is None, r["file"] or "", r["line"] or 0))


def resolve_chapter(store: TextKBStore, target: str | Path) -> str:
    """The root-relative name of a chapter given by a path from here or from the project folder."""
    here = Path(target).resolve()
    path = here if here.is_file() else (store.root / target).resolve()
    if not path.is_file() or not path.is_relative_to(store.root):
        raise IcebergServiceError(
            f"No file {str(target)!r} in {store.root}", advice="Name a Markdown chapter inside the project folder"
        )
    doc = path.relative_to(store.root).as_posix()
    if not in_project(store.root, doc, store.config):
        raise IcebergServiceError(f"{doc} is outside this project", advice="Check the project root and exclude list")
    if not drift.is_chapter(doc):
        raise IcebergServiceError(f"{doc} is not a chapter", advice="Name the Markdown file, not its .ikb file")
    return doc


def check_project(
    store: TextKBStore,
    *,
    chapter: str | Path | None = None,
    base: str | None = None,
    no_base: bool = False,
    as_author: bool | None = None,
    pack: Pack | None = None,
    include_suppressed: bool = False,
) -> dict[str, Any]:
    """Everything wrong with a project, as data: nothing is raised for what the check finds.

    The records are compared with those in git at `base` (default `HEAD`), as an edit by an agent unless
    `as_author`. With no commit to compare with, `base` in the result is None.
    """
    doc = None if chapter is None else resolve_chapter(store, chapter)
    use_pack = pack or store.pack
    maps = store.raw_maps()
    try:
        revision = None if no_base else read_revision(store.root, store.config, base)
    except GitRefError as exc:
        raise IcebergServiceError(str(exc), advice="Name an existing commit in --base, or pass --no-base") from exc
    if revision is None:
        compared = None
        found = validator.validate_raw_maps(maps, pack=use_pack).diagnostics
    else:
        before, unread = parse_text_files(revision.files)
        compared = {
            "ref": revision.ref,
            "commit": revision.commit,
            "unread_lines": len(before.errors) + len(unread),
        }
        ctx = build_commit_context(as_author=as_author)
        found = validator.validate_transaction(before.maps, maps, ctx, pack=use_pack).all_diagnostics
    allowed = validator.apply_allows(found, maps, store.allows)
    # An @allow that does not hold is a fault of its own line, not of the record it names.
    faults = [r.diagnostic for r in allowed.refused]
    rows = _in_order([
        *(_row(d, store.locations.get(d.subject_id)) for d in allowed.active if d not in faults),
        *(_row(r.diagnostic, r.allow) for r in allowed.refused),
    ])
    rows = [*(_row(e, e) for e in store.parse_errors), *rows]
    errors = [r for r in rows if r["severity"] == "error"]
    source = spans.ProseSource(root=store.root)
    result: dict[str, Any] = {
        "ok": not errors,
        **({"advice": errors[0]["advice"]} if errors else {}),
        "root": str(store.root),
        "pack": use_pack,
        "files": len(store.files),
        "records": sum(len(entries) for entries in maps.values()),
        "base": compared,
        "error_count": len(errors),
        "warning_count": len(rows) - len(errors),
        "suppressed_count": len(allowed.suppressed),
        "diagnostics": rows,
        "stamps": drift.freshness(store, source),
    }
    if include_suppressed:
        result["suppressed"] = [
            {
                "allow": s.allow.model_dump(mode="json"),
                "diagnostic": _row(s.diagnostic, store.locations.get(s.diagnostic.subject_id)),
            }
            for s in allowed.suppressed
        ]
    if doc is not None:
        result["chapter"] = _chapter(store, source, doc)
    return result


def _chapter(store: TextKBStore, source: spans.ProseSource, doc: str) -> dict[str, Any]:
    status, live, changes = drift.chapter_state(store, source, doc)
    quotes = spans.verify_spans(store, source, doc_ids=[doc])["findings"]
    at = {f["record_id"]: store.locations[f["record_id"]].model_dump() for f in quotes}
    return {
        "doc_id": doc,
        "status": status,
        "paragraphs": len(live),
        "changes": changes,
        "unanchored": [{**f, **at[f["record_id"]]} for f in quotes],
    }


def list_warnings(store: TextKBStore, *, suppressed: bool = False, **check: Any) -> dict[str, Any]:
    """The warnings in force, each with the `@allow` that would suppress it, or those already suppressed."""
    refuse_unread(store.parse_errors)
    result = check_project(store, include_suppressed=True, **check)
    if suppressed:
        return {"ok": True, "base": result["base"], "suppressed": result["suppressed"]}
    maps = store.raw_maps()
    by = "author" if build_commit_context(as_author=check.get("as_author")).allow_trust_override else "agent"
    warnings = []
    for row in result["diagnostics"]:
        if row["severity"] != "warning":
            continue
        refs = [w for w in row["witness_ids"] if w != row["subject_id"] and w in store.locations]
        digest = iceberg_core.allow_hash(maps, row["subject_id"], refs)
        if digest is not None and row["code"] != "suppression-stale":
            named = f", refs=[{', '.join(refs)}]" if refs else ""
            row = {
                **row,
                "allow": f'@allow({row["code"]}, target={row["subject_id"]}{named}, hash={digest}, by={by}, reason="…")',
            }
        warnings.append(row)
    return {"ok": True, "base": result["base"], "warnings": warnings, "suppressed_count": result["suppressed_count"]}


def _write(files: Mapping[Path, bytes], originals: Mapping[Path, bytes]) -> None:
    try:
        write_all(files, originals)
    except ChangedMeanwhileError as exc:
        raise IcebergServiceError(str(exc), advice="Run the command again") from exc
    except PartialWriteError as exc:
        raise IcebergServiceError(
            str(exc), advice="Move each old text back over its file, then run the command again"
        ) from exc


def stamp_chapter(
    root: TextKBStore | str | Path, chapter: str | Path, *, page: int | None = None, unchanged: bool = False
) -> dict[str, Any]:
    """Record in the chapter's `.ikb` file that its notes were reviewed against the prose as it is now.

    Prose that changed while the notes did not is refused unless the caller says, with `unchanged`, that they
    read it and nothing needs recording: otherwise a stamp could be renewed without anyone looking.
    """
    folder = root.root if isinstance(root, TextKBStore) else Path(root)
    with exclusive_dir_lock(folder):
        return _stamp(open_project(folder), chapter, page, unchanged)


def _stamp(store: TextKBStore, chapter: str | Path, page: int | None, unchanged: bool) -> dict[str, Any]:
    refuse_unread(store.parse_errors)
    doc = resolve_chapter(store, chapter)
    name = drift.sidecar_of(doc)
    path = store.root / name
    if path.is_symlink() or not is_kb_file(name, store.config):
        raise IcebergServiceError(
            f"{name} would not be read as part of the project",
            advice=f"Use a regular file outside hidden folders and exclude in {CONFIG_NAME}",
        )
    status, live, changes = drift.chapter_state(store, spans.ProseSource(root=store.root), doc)
    if status == "missing":
        raise IcebergServiceError(f"{doc} is not UTF-8 text", advice=f"Save {doc} as UTF-8")
    last = drift.stamp_of(store, doc)
    records = drift.records_digest(store, doc)
    if last is not None and changes and last.records in (None, records) and not unchanged:
        raise IcebergValidationError({
            "ok": False,
            "advice": f"Read the changed paragraphs and record what they change in {name}, then stamp again; "
            "if they change nothing, pass --unchanged",
            "error": f"{doc} changed since its last stamp, and no record in {name} did",
            "doc_id": doc,
            "changes": changes,
        })
    if page is None and last is not None:
        page = last.page
    args = [
        *([] if page is None else [f"page={page}"]),
        f"records={records}",
        f"paragraphs=[{', '.join(f'{p.label}:{p.hash}' for p in live)}]",
    ]
    stamp = f"@reviewed-at {' '.join(args)}"
    before = path.read_bytes() if path.exists() else None
    after = drift.with_stamp((before or b"").decode("utf-8"), stamp).encode()
    if after != before:
        _write({path: after}, {} if before is None else {path: before})
    return {
        "ok": True, "doc_id": doc, "sidecar": name, "first": last is None,
        "page": page, "records": records, "paragraphs": len(live), "changes": changes,
    }


def format_files(
    paths: Sequence[str | Path] = (), *, root: str | Path | None = None, check: bool = False
) -> dict[str, Any]:
    """Rewrite the record lines of `.ikb` files in canonical form. What each record says is kept exactly.

    No default is filled in: an `@allow` holds for a record as written. Comments, blank lines, directives and the
    order of lines stay. A line that cannot be read stops it before any file is written.
    """
    if paths:
        found = [p for path in map(Path, paths) for p in (sorted(path.rglob("*.ikb")) if path.is_dir() else [path])]
        names = {path: str(path) for path in found}
    else:
        store = open_project(root)
        names = {store.root / doc: doc for doc in store.files if doc.lower().endswith(".ikb")}
    if bad := [
        name for path, name in names.items()
        if path.suffix.lower() != ".ikb" or path.is_symlink() or not path.is_file()
    ]:
        raise IcebergServiceError(f"Not an .ikb file: {', '.join(bad)}", advice="Name .ikb files, or folders of them")
    changed: dict[Path, bytes] = {}
    originals: dict[Path, bytes] = {}
    for path, name in names.items():
        raw = path.read_bytes()
        parsed, unread = parse_text_files([(name, raw)])
        refuse_unread([*unread, *parsed.errors])
        lines = [line.strip() for line in raw.decode("utf-8").split("\n")]
        for map_name, entries in parsed.maps.items():
            for rid, record in entries.items():
                lines[parsed.locations[rid].line - 1] = render_fields(map_name, json.loads(record))
        text = "\n".join(lines).rstrip("\n")
        if (after := (text + "\n" if text else "").encode()) != raw:
            back = parse_dsl_files([(name, text)])
            if back.errors or back.maps != parsed.maps or back.allows != parsed.allows or back.stamps != parsed.stamps:
                raise IcebergServiceError(
                    f"Formatting would change the contents of {name}", advice="Leave this file unformatted"
                )
            changed[path.resolve()], originals[path.resolve()] = after, raw
    if changed and not check:
        _write(changed, originals)
    by_path = {path.resolve(): name for path, name in names.items()}
    return {"ok": not (check and changed), "files": len(names), "changed": [by_path[p] for p in changed], "check": check}


def export_project(
    loro_path: str | Path, out_dir: str | Path, *, branch: str = "main", force: bool = False
) -> dict[str, Any]:
    """Copy one branch of a `.loro` store, records of every status included, into a new text project.

    Every record is parsed back and compared before anything is written. One that would not survive is
    refused unless `force`.
    """
    store = open_store(loro_path)
    maps = store.raw_maps(branch)
    out = Path(out_dir)
    if any(folder.is_symlink() for folder in (out, *out.parents)):
        raise IcebergServiceError(f"Linked export path: {out}", advice="Name the destination folder directly")
    targets = (out / _WORLD_FILE, out / CONFIG_NAME)
    if taken := [str(path) for path in targets if path.exists() or path.is_symlink()]:
        raise IcebergServiceError(f"Already there: {', '.join(taken)}", advice="Export into a new folder")
    records = {name: {rid: deserialize_record(name, raw) for rid, raw in maps[name].items()} for name in MAP_NAMES}
    origin = " ".join(f"{Path(loro_path).name}, branch {branch}".splitlines())
    lines = [f"# Exported from {origin}."]
    for name, entries in records.items():
        if entries:
            lines += ["", f"# {name if name != 'reader' else 'reader knowledge'}"]
            order = sorted(entries.values(), key=lambda r: (getattr(r, "kind", ""), r.id))
            lines += [render_record(r) for r in order]
    text = "\n".join(lines) + "\n"
    back = parse_dsl_files([(_WORLD_FILE, text)]).maps
    lost = sorted(rid for name, entries in records.items() for rid, r in entries.items() if not _same(name, r, back))
    if lost and not force:
        raise IcebergValidationError({
            "ok": False,
            "advice": "Correct these records in the store, or pass --force to export them as they come out",
            "error": f"Text would not hold these records whole: {', '.join(lost)}",
            "records": lost,
        })
    out.mkdir(parents=True, exist_ok=True)
    with (out / CONFIG_NAME).open("x", encoding="utf-8", newline="\n") as config:
        config.write(f'pack = "{store.pack}"\n')
    with (out / _WORLD_FILE).open("x", encoding="utf-8", newline="\n") as world:
        world.write(text)
    return {
        "ok": True,
        "out": str(out),
        "files": [CONFIG_NAME, _WORLD_FILE],
        "branch_id": branch,
        "records": sum(len(entries) for entries in records.values()),
        "changed_records": lost,
        "other_branches": sorted(b["branch_id"] for b in store.list_branches() if b["branch_id"] != branch),
    }


def _same(name: str, record: Any, back: Mapping[str, Mapping[str, str]]) -> bool:
    raw = back[name].get(record.id)
    try:
        return raw is not None and serialize_record(deserialize_record(name, raw)) == serialize_record(record)
    except ValueError:
        return False
