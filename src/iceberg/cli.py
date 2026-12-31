"""Patch-style `iceberg` / `ikb` CLI backed by `iceberg.service`."""

from __future__ import annotations

import argparse
import json
import shlex
import sys
from collections.abc import Callable, Sequence
from importlib.resources import files
from pathlib import Path
from typing import Any, NoReturn, TextIO, get_args

from . import schema, service
from .errors import IcebergServiceError, IcebergValidationError, describe, dump_diagnostics
from .markdown import base_line, change_line, chapter_lines, check_brief, diagnostic_line, stamps_line, suppressed_line
from .store import MIGRATE_FLAGS, KBReader, KBStore, TextKBStore

SKILL_PAGES = {"main": "SKILL.md", "errors": "references/errors.md", "schema": "references/schema.md"}
type Handler = Callable[[argparse.Namespace], int]


class _Parser(argparse.ArgumentParser):
    """Reports a bad command line like any other usage error, where argparse would exit with 2."""

    def error(self, message: str) -> NoReturn:
        raise IcebergServiceError(message, advice=f"See '{self.prog} --help'")

    def _check_value(self, action: argparse.Action, value: Any) -> None:
        if action.choices is not None and value not in action.choices:
            name = "/".join(action.option_strings) or action.metavar or action.dest
            raise IcebergServiceError(
                f"{self.prog}: {value!r} is not a valid {name}",
                advice=f"Use one of the valid options for {name}",
                valid_options=action.choices,
            )


_KB_HELP = "A .loro store to use in place of the text project (or IKB_PATH; needs the [loro] extra)"
_ROOT_HELP = (
    "Project folder of .ikb and .md files (default: the nearest with iceberg.toml or .git); "
    "with --kb, the manuscript folder"
)


def _common_flags() -> argparse.ArgumentParser:
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("--kb", default=argparse.SUPPRESS, help=_KB_HELP)
    common.add_argument("--root", default=argparse.SUPPRESS, help=_ROOT_HELP)
    common.add_argument("--branch", default=argparse.SUPPRESS, help="Branch ID (default: main)")
    common.add_argument("--json", action="store_true", default=argparse.SUPPRESS, help="Output structured JSON")
    return common


def _add_read_flags(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("--page", type=int, default=None, help="Page cutoff (syuzhet)")
    parser.add_argument(
        "--story", "--at-world-time", dest="story", type=int, default=None, help="World-time cutoff (fabula)"
    )
    parser.add_argument("--include-tentative", action="store_true", default=False)
    parser.add_argument("--include-undated", action="store_true", default=False)
    _add_rating_flag(parser)


def _add_rating_flag(parser: argparse._ActionsContainer) -> None:
    parser.add_argument(
        "--max-content-rating",
        choices=get_args(schema.ContentRating),
        default=None,
        help="Redact the prose of records rated above this",
    )


def _add_projection_flags(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("--mode", choices=("author", "pov", "reader"), default="author")
    parser.add_argument("--pov", default=None, help="POV character ID (required when --mode pov)")
    _add_read_flags(parser)


def _add_quote_flag(parser: argparse.ArgumentParser) -> None:
    parser.add_argument(
        "--include-quotes",
        action="store_true",
        default=False,
        help="With --mode reader: quote the events, reveals and signals dated by --page",
    )


def _add_detail_flag(parser: argparse.ArgumentParser) -> None:
    parser.add_argument(
        "--detail",
        choices=("full", "compact", "names_only"),
        default="full",
        help="compact drops spans and bookkeeping; names_only keeps one short line per record",
    )


def _add_base_flags(parser: argparse.ArgumentParser) -> None:
    base = parser.add_mutually_exclusive_group()
    base.add_argument("--base", default=None, metavar="REF", help="Compare with this git commit (default: HEAD)")
    base.add_argument("--no-base", action="store_true", default=False, help="Do not compare with git")
    parser.add_argument(
        "--as", dest="as_role", choices=("agent", "author"), default=None,
        help="Whose edits these are; only the author may open secrets or change locked rules (default: agent)",
    )


def _texts_flag() -> argparse.ArgumentParser:
    prose = argparse.ArgumentParser(add_help=False)
    prose.add_argument("--texts-json", default=None, help='JSON file {"doc_id" or "doc_id:block_id": text}')
    return prose


def _add_format_flag(parser: argparse.ArgumentParser) -> None:
    parser.add_argument(
        "--format", dest="view", choices=("text", "json", "md"), default="text",
        help="md is a Markdown brief to read or to paste into a prompt; json is the same as --json",
    )


def _scope(args: argparse.Namespace) -> dict[str, Any]:
    return {
        "branch": args.branch,
        "mode": args.mode,
        "pov": args.pov,
        "page": args.page,
        "story": args.story,
        "include_tentative": args.include_tentative,
        "include_undated_reveals": args.include_undated,
        "include_quotes": getattr(args, "include_quotes", False),
        "max_content_rating": args.max_content_rating,
    }


def _comments(result: dict[str, Any]) -> list[str]:
    """What a slice worked out, as `#` lines that `ikb apply` skips."""

    def value(v: Any) -> str:
        return v if isinstance(v, str) else json.dumps(v, ensure_ascii=False)

    lines = [
        f"# {rid}: " + ", ".join(f"{k}={value(v)}" for k, v in note.items()) for rid, note in result["notes"].items()
    ]
    if totals := result.get("totals"):
        lines.append("# " + ", ".join(f"{k}: {v}" for k, v in totals.items()))
    if result["truncated"]:
        lines.append("# more than --limit; this list is cut short")
    return lines


def _split_csv(value: str | None) -> list[str] | None:
    if value is None:
        return None
    parts = [p.strip() for p in value.split(",") if p.strip()]
    return parts or None


def _load_json(path: str) -> Any:
    try:
        return json.loads(sys.stdin.read() if path == "-" else Path(path).read_bytes())
    except (OSError, ValueError) as exc:
        raise IcebergServiceError(f"Cannot read JSON from {path}: {exc}") from exc


def _prose_source(args: argparse.Namespace, default_root: str | Path | None) -> dict[str, Any]:
    if args.texts_json is None:
        return {"root": args.root or default_root}
    texts = _load_json(args.texts_json)
    if not isinstance(texts, dict):
        raise IcebergServiceError("--texts-json must hold a JSON object")
    return {"texts": texts}


def _manuscript(args: argparse.Namespace) -> Path:
    """Where prose is when `--root` does not say: the text project, or beside a store the current folder."""
    source = service.resolve_kb(args.kb, args.root)
    return source if source.is_dir() else Path.cwd()


def _home(store: KBReader, otherwise: Path | None) -> Path | None:
    return store.root if isinstance(store, TextKBStore) else otherwise


def _print_json(data: Any) -> None:
    print(json.dumps(data, ensure_ascii=False, indent=2))


def _print_diagnostics(diagnostics: Sequence[dict[str, Any]], out: TextIO) -> None:
    for d in diagnostics:
        if d.get("file"):
            print(diagnostic_line(d), file=out)
            continue
        where = " ".join(x for x in (d["subject_id"], d["field"]) if x)
        print(f"{d['severity']}: {d['advice'] or d['message']}", file=out)
        print(f"  {d['rule_id']} [{d['code']}] {where}: {d['message']}", file=out)


def _print_spans(spans: list[dict[str, Any]], indent: str) -> None:
    for s in spans:
        at = s.get("live", {}).get("found_at") or ([s] if "start" in s else [])
        where = ":".join(str(x) for x in (s["doc_id"], s.get("block_id")) if x)
        where += "".join(f":{a['start']}-{a['end']}" for a in at[:1])
        status = f" [{s['live']['status']}]" if "live" in s else ""
        print(f"{indent}{where}{status}" + (f" “{s['quote']}”" if s.get("quote") else ""))


def _print_failure(payload: dict[str, Any]) -> None:
    """What to do comes first, then why."""
    out = sys.stderr
    if "error" in payload:
        print(f"error: {payload.get('advice') or payload['error']}", file=out)
        if payload.get("advice"):
            print(f"  {payload['error']}", file=out)
        if options := payload.get("valid_options"):
            print(f"  valid options: {', '.join(options)}", file=out)
        for e in payload.get("errors", ()):
            print(f"  edit {e['edit_index']} [{e['reason']}]: {e['message']}", file=out)
        for change in payload.get("changes", ()):
            print(f"  {change_line(payload['doc_id'], change)}", file=out)
        _print_diagnostics(payload.get("diagnostics", ()), out)
        return
    if conflicts := payload.get("conflicts"):
        print(f"error: {payload['advice']}", file=out)
        for c in conflicts:
            print(f"  {c['kind']} {c['record_id']}: {c['message']}", file=out)
    errors = payload.get("new_errors", [d for d in payload["diagnostics"] if d["severity"] == "error"])
    _print_diagnostics(errors, out)
    if errors:
        print("Each rule and how to repair it: iceberg skill show errors", file=out)


def _with_store(fn: Callable[[argparse.Namespace, KBStore], int]) -> Handler:
    def handler(args: argparse.Namespace) -> int:
        return fn(args, service.open_store(args.kb))

    return handler


def _with_reader(fn: Callable[[argparse.Namespace, KBReader], int]) -> Handler:
    def handler(args: argparse.Namespace) -> int:
        return fn(args, service.open_reader(args.kb, root=args.root))

    return handler


def _text_project(args: argparse.Namespace) -> TextKBStore:
    source = service.resolve_kb(args.kb, args.root)
    if not source.is_dir():
        raise IcebergServiceError(
            f"'ikb {args.command}' works on the text files of a project, not on {source}",
            advice="Leave out --kb and unset IKB_PATH, or copy the store to text with 'ikb export --from-loro'",
        )
    return service.open_project(source)


# ---------------------------------------------------------------------------
# Command Handlers
# ---------------------------------------------------------------------------
def _cmd_init(args: argparse.Namespace) -> int:
    result = service.init_kb(args.kb, pack=args.pack, force=args.force)
    if args.json:
        _print_json(result)
    else:
        print(f"Initialized Iceberg KB ({result['pack']}) at {result['kb_path']} [frontier={result['frontier']}]")
    return 0


def _cmd_migrate(args: argparse.Namespace) -> int:
    from .migrate_loro import migrate_loro

    # argparse requires exactly one of the options.
    version, (source, destination) = next(
        (v, paths) for v, flag in MIGRATE_FLAGS.items() if (paths := getattr(args, flag)) is not None
    )
    results = migrate_loro(source, destination, version=version, default_commitment=args.default_commitment)
    if args.json:
        _print_json({
            "ok": True,
            "destination": str(destination),
            "validation": {branch: result.model_dump(mode="json") for branch, result in results.items()},
        })
    else:
        print(f"Migrated {len(results)} branch(es) to {destination}")
        for branch, result in results.items():
            if result.diagnostics:
                print(f"{branch}:")
            _print_diagnostics(dump_diagnostics(result.diagnostics), sys.stdout)
    return 0


def _cmd_mcp(args: argparse.Namespace) -> int:
    from .mcp_server import create_mcp_server

    server = create_mcp_server(
        args.kb,
        profile=args.profile,
        branch=args.branch,
        lock_mode=args.lock_mode,
        lock_pov=args.lock_pov,
        lock_page=args.lock_page,
        lock_story=args.lock_story,
        include_quotes=args.include_quotes,
        max_content_rating=args.max_content_rating,
        root_dir=args.root,
    )
    server.run(transport="stdio", show_banner=False)
    return 0


def _cmd_skill_path(args: argparse.Namespace) -> int:
    text = str(files("iceberg") / "skills")
    if args.json:
        _print_json({"ok": True, "path": text})
    else:
        print(text.rstrip("\n"))
    return 0


def _cmd_skill_show(args: argparse.Namespace) -> int:
    text = (files("iceberg") / "skills" / SKILL_PAGES[args.page]).read_text(encoding="utf-8")
    if args.json:
        _print_json({"ok": True, "content": text})
    else:
        print(text.rstrip("\n"))
    return 0


@_with_store
def _cmd_node(args: argparse.Namespace, store: KBStore) -> int:
    updates = service.parse_set_pairs(args.sets)
    result = service.upsert_node(
        store,
        args.node_id,
        kind=args.kind,
        updates=updates,
        doc=args.doc,
        quote=args.quote,
        branch=args.branch,
    )
    if args.json:
        _print_json(result)
    else:
        verb = "Created" if result["created"] else "Updated"
        print(f"{verb} {result['kind']} {result['id']} [frontier={result['frontier']}]")
    return 0


@_with_store
def _cmd_edge(args: argparse.Namespace, store: KBStore) -> int:
    props = None
    if args.props is not None:
        try:
            props = json.loads(args.props)
        except json.JSONDecodeError as exc:
            raise IcebergServiceError(f"Invalid --props JSON: {exc}") from exc
        if not isinstance(props, dict):
            raise IcebergServiceError("--props must be a JSON object")
    result = service.assert_edge(
        store,
        args.src,
        args.rel,
        args.dst,
        edge_id=args.edge_id,
        props=props,
        doc=args.doc,
        quote=args.quote,
        idempotency_key=args.idempotency_key,
        canon_status=args.canon_status,
        provenance=args.provenance,
        scaffolding=args.scaffolding,
        branch=args.branch,
    )
    if args.json:
        _print_json(result)
    else:
        print(f"Asserted {result['id']}: {result['src']} -{result['rel']}-> {result['dst']}")
    return 0


@_with_store
def _cmd_belief(args: argparse.Namespace, store: KBStore) -> int:
    val = None if args.value is None else service.parse_set_value(args.value)
    result = service.assert_belief(
        store,
        args.holder,
        args.state,
        args.target,
        acquisition=args.via,
        belief_id=args.belief_id,
        source_event=args.source_event,
        origin_event_id=args.origin_event,
        delivery_id=args.delivery,
        modality=args.modality,
        value=val,
        doc=args.doc,
        quote=args.quote,
        canon_status=args.canon_status,
        provenance=args.provenance,
        scaffolding=args.scaffolding,
        branch=args.branch,
    )
    if args.json:
        _print_json(result)
    else:
        print(f"Asserted belief {result['id']}: {result['holder']} -> {result['target']}")
    return 0


@_with_store
def _cmd_delivery(args: argparse.Namespace, store: KBStore) -> int:
    addressed = _split_csv(args.addressed_to) or []
    result = service.record_delivery(
        store,
        args.recipient,
        args.channel,
        summary=args.summary,
        delivery_id=args.delivery_id,
        speech=args.speech,
        event_id=args.event,
        fact_id=args.fact,
        t_story=args.t_story,
        seq=args.seq,
        addressed_to=addressed,
        doc=args.doc,
        quote=args.quote,
        canon_status=args.canon_status,
        provenance=args.provenance,
        scaffolding=args.scaffolding,
        branch=args.branch,
    )
    if args.json:
        _print_json(result)
    else:
        print(f"Recorded delivery {result['id']} to {result['recipient_id']} ({result['channel']})")
    return 0


@_with_store
def _cmd_reader(args: argparse.Namespace, store: KBStore) -> int:
    result = service.assert_reader(
        store,
        args.target,
        reader_id=args.reader_id,
        exposure=args.exposure,
        revealed_at_page=args.page,
        narrator_id=args.narrator,
        reliability=args.reliability,
        framing=args.framing,
        omitted_by_narrator=args.omitted,
        doc=args.doc,
        quote=args.quote,
        canon_status=args.canon_status,
        provenance=args.provenance,
        scaffolding=args.scaffolding,
        branch=args.branch,
    )
    if args.json:
        _print_json(result)
    else:
        print(f"Asserted reader knowledge {result['id']} for {result['target']}")
    return 0


@_with_store
def _cmd_signal(args: argparse.Namespace, store: KBStore) -> int:
    result = service.assert_signal(
        store,
        args.concept,
        args.value,
        signal_id=args.signal_id,
        target=args.target,
        t_page=args.page,
        t_story=args.story,
        phase=args.phase,
        phase_label=args.phase_label,
        cycle=args.cycle,
        note=args.note,
        secret=args.secret,
        doc=args.doc,
        quote=args.quote,
        canon_status=args.canon_status,
        provenance=args.provenance,
        scaffolding=args.scaffolding,
        branch=args.branch,
    )
    if args.json:
        _print_json(result)
    else:
        print(f"Asserted signal {result['id']}: {result['concept']}={result['value']}")
    return 0


@_with_store
def _cmd_set_aside(args: argparse.Namespace, store: KBStore) -> int:
    set_aside = service.retract_record if args.command == "retract" else service.shelve_record
    result = set_aside(store, args.record_id, reason=args.reason, branch=args.branch)
    if args.json:
        _print_json(result)
    else:
        verb = "Retracted" if args.command == "retract" else "Shelved"
        print(f"{verb} {result['id']} ({len(result['affected_dependents'])} dependent warning(s))")
        _print_diagnostics(result["affected_dependents"], sys.stdout)
    return 0


@_with_store
def _cmd_workshop_list(args: argparse.Namespace, store: KBStore) -> int:
    result = service.list_workshop(
        store,
        status=args.status,
        tags=_split_csv(args.tags),
        limit=args.limit,
        branch=args.branch,
        max_content_rating=args.max_content_rating,
    )
    if args.json:
        _print_json(result)
    else:
        for item in result["items"]:
            why = f" — {item['reason']}" if item["reason"] else ""
            print(f"{item['id']}\t[{item['kind']} {item['canon_status']}]\t{item['label']}{why}")
        if result["truncated"]:
            print(f"# {len(result['items'])} of {result['total']}; raise --limit or filter")
    return 0


@_with_store
def _cmd_workshop_revive(args: argparse.Namespace, store: KBStore) -> int:
    result = service.revive_record(
        store, args.record_id, status=args.status, reason=args.reason, branch=args.branch
    )
    if args.json:
        _print_json(result)
    else:
        why = f": {result['was_because']}" if result["was_because"] else ""
        print(f"Revived {result['id']} as {result['canon_status']} (was {result['was']}{why})")
    return 0


@_with_store
def _cmd_dismantle(args: argparse.Namespace, store: KBStore) -> int:
    result = service.dismantle_scaffolding(
        store, args.record_id, status=args.status, reason=args.reason, dry_run=args.dry_run, branch=args.branch
    )
    if args.json:
        _print_json(result)
    else:
        tag = "Would take down" if result["dry_run"] else "Took down"
        print(f"{tag} {len(result['dismantled'])} record(s): {', '.join(result['dismantled'])}")
        if result["restored"]:
            print(f"back in force: {', '.join(result['restored'])}")
        if result["remaining_scaffolding"]:
            print(f"scaffolding left: {', '.join(result['remaining_scaffolding'])}")
    return 0


@_with_reader
def _cmd_recall(args: argparse.Namespace, store: KBReader) -> int:
    result = service.recall_record(store, args.record_id, **_prose_source(args, _home(store, None)), **_scope(args))
    if args.json:
        _print_json(result)
    else:
        print(result["rendered"])
        _print_spans(result["spans"], "")
        for plant in result["plants"]:
            page = "no page" if plant["page"] is None else f"page {plant['page']}"
            print(f"planted by {plant['id']} ({page}, via {', '.join(plant['via'])}): {plant['label']}")
            _print_spans(plant["spans"], "  ")
    return 0


@_with_store
def _cmd_supersede(args: argparse.Namespace, store: KBStore) -> int:
    replacement_json = None
    if args.with_json is not None:
        replacement_json = sys.stdin.read() if args.with_json == "-" else args.with_json
    updates = service.parse_set_pairs(args.sets) if args.sets else None
    result = service.supersede_record(
        store,
        args.old_id,
        replacement_json=replacement_json,
        new_id=args.new_id,
        updates=updates,
        doc=args.doc,
        quote=args.quote,
        branch=args.branch,
    )
    if args.json:
        _print_json(result)
    else:
        print(f"Superseded {result['old_id']} -> {result['new_id']}")
    return 0


@_with_store
def _cmd_apply(args: argparse.Namespace, store: KBStore) -> int:
    if args.file_path is not None:
        p = Path(args.file_path)
        if not p.exists():
            raise IcebergServiceError(f"Batch file not found: {p}")
        text = p.read_text(encoding="utf-8")
    else:
        text = sys.stdin.read()
    result = service.apply_batch(store, text, fmt=args.fmt, branch=args.branch, dry_run=args.dry_run)
    if args.json:
        _print_json(result)
    else:
        tag = "Dry-run OK" if result["dry_run"] else "Applied"
        print(f"{tag}: {result['op_count']} op(s) ({result['format']}) [frontier={result['frontier']}]")
    return 0


def _against(args: argparse.Namespace) -> dict[str, Any]:
    return {
        "base": args.base,
        "no_base": args.no_base,
        "as_author": None if args.as_role is None else args.as_role == "author",
    }


def _cmd_check(args: argparse.Namespace) -> int:
    source = service.resolve_kb(args.kb, args.root)
    if not source.is_dir():
        return _check_store(args, service.open_store(source))
    result = service.check_project(
        service.open_project(source),
        chapter=args.chapter,
        pack=args.pack,
        include_suppressed=args.include_suppressed,
        **_against(args),
    )
    if args.json:
        _print_json(result)
    elif args.view == "md":
        print(check_brief(result))
    else:
        for row in result["diagnostics"]:
            print(diagnostic_line(row))
        for row in result.get("suppressed", ()):
            print(suppressed_line(row))
        if chapter := result.get("chapter"):
            print(f"{chapter['doc_id']}: {chapter['status']}, {chapter['paragraphs']} paragraph(s)")
            for line in chapter_lines(chapter):
                print(line)
        print(base_line(result))
        if result["stamps"]:
            print(stamps_line(result["stamps"]))
            for at in result["stamps"]["misplaced"]:
                print(f"{at}: this stamp counts for nothing; only one in CHAPTER.md.ikb does")
        print(
            f"{'OK' if result['ok'] else 'FAILED'}: {result['records']} record(s) in {result['files']} file(s), "
            f"{result['error_count']} error(s), {result['warning_count']} warning(s), "
            f"{result['suppressed_count']} accepted"
        )
    return 0 if result["ok"] else 2


def _check_store(args: argparse.Namespace, store: KBStore) -> int:
    if args.chapter or args.base or args.no_base or args.as_role or args.include_suppressed:
        raise IcebergServiceError(
            "A .loro store has no chapters, git base or @allow lines to check",
            advice="Leave out CHAPTER, --base, --no-base, --as and --include-suppressed, or check a text project",
        )
    try:
        result = service.check_kb(store, branch=args.branch, pack=args.pack)
    except IcebergValidationError as exc:
        if args.view != "md" or args.json:
            raise
        print(check_brief(exc.payload))
        return 2
    if args.json:
        _print_json(result)
    elif args.view == "md":
        print(check_brief(result))
    else:
        print(
            f"OK ({result['pack']}, branch={result['branch_id']}, "
            f"warnings={result['warning_count']}, frontier={result['frontier']})"
        )
        _print_diagnostics(result["diagnostics"], sys.stdout)
    return 0


def _cmd_warnings(args: argparse.Namespace) -> int:
    result = service.list_warnings(_text_project(args), suppressed=args.suppressed, **_against(args))
    if args.json:
        _print_json(result)
        return 0
    if args.suppressed:
        for row in result["suppressed"]:
            print(suppressed_line(row))
            print(f"  {diagnostic_line(row['diagnostic'])}")
    else:
        for row in result["warnings"]:
            print(diagnostic_line(row))
            if "allow" in row:
                print(f"  to accept it: {row['allow']}")
    print(base_line(result))
    return 0


def _cmd_stamp(args: argparse.Namespace) -> int:
    result = service.stamp_chapter(_text_project(args), args.chapter, page=args.page, unchanged=args.unchanged)
    if args.json:
        _print_json(result)
    else:
        for change in result["changes"]:
            print(change_line(result["doc_id"], change))
        since = "first stamp" if result["first"] else f"{len(result['changes'])} change(s) since the last stamp"
        print(f"Stamped {result['paragraphs']} paragraph(s) in {result['sidecar']} ({since})")
    return 0


def _cmd_fmt(args: argparse.Namespace) -> int:
    result = service.format_files(args.paths, root=args.root, check=args.check)
    if args.json:
        _print_json(result)
    else:
        for name in result["changed"]:
            print(f"{'Would format' if args.check else 'Formatted'} {name}")
        print(f"{result['files'] - len(result['changed'])} file(s) already formatted")
    return 0 if result["ok"] else 2


@_with_reader
def _cmd_pov(args: argparse.Namespace, store: KBReader) -> int:
    result = service.get_pov(
        store,
        args.char_id,
        place_id=args.place,
        char_ids=_split_csv(args.chars),
        branch=args.branch,
        as_of_page=args.page,
        as_of_story=args.story,
        include_tentative=args.include_tentative,
        include_undated_reveals=args.include_undated,
        max_content_rating=args.max_content_rating,
        detail=args.detail,
        limit=args.limit,
        markdown=args.view == "md",
    )
    if args.json:
        _print_json(result)
    else:
        print(result["rendered"])
    return 0


@_with_reader
def _cmd_find(args: argparse.Namespace, store: KBReader) -> int:
    result = service.find_in_kb(
        store,
        args.query,
        kinds=_split_csv(args.kinds),  # type: ignore[arg-type]
        limit=args.limit,
        **_scope(args),
    )
    if args.json:
        _print_json(result)
    else:
        for hit in result["nodes"]:
            print(f"{hit['node_id']}\t[{hit['kind']}]\t{hit['label']}")
    return 0


@_with_reader
def _cmd_clusters(args: argparse.Namespace, store: KBReader) -> int:
    result = service.list_kb_clusters(
        store,
        lens=args.lens,
        page_size=args.page_size,
        **_scope(args),
    )
    if args.json:
        _print_json(result)
    else:
        for c in result["clusters"]:
            total = sum(c["member_counts"].values())
            print(f"{c['cluster_id']}\t{c['label']} ({total} nodes, alerts={c['active_alert_count']})")
    return 0


@_with_reader
def _cmd_expand(args: argparse.Namespace, store: KBReader) -> int:
    result = service.expand_kb_cluster(
        store,
        args.cluster_id,
        kinds=_split_csv(args.kinds),  # type: ignore[arg-type]
        limit=args.limit,
        detail=args.detail,
        **_scope(args),
    )
    if args.json:
        _print_json(result)
    else:
        print(f"# {result['cluster_id']} — {result['label']}")
        for section in ("nodes", "constraints", "open_threads"):
            for item in result[section]:
                print(f"  {item['node_id']}\t[{item['kind']}]\t{item['label']}")
                for quote in item.get("quotes", ()):
                    print(f"    “{quote}”")
    return 0


@_with_reader
def _cmd_slice(args: argparse.Namespace, store: KBReader) -> int:
    result = service.run_slice(
        store,
        args.slice_name,
        args.target_id,
        branch=args.branch,
        as_of_page=args.page,
        as_of_story=args.story,
        include_tentative=args.include_tentative,
        include_undated_reveals=args.include_undated,
        max_hops=args.max_hops,
        kind=args.kind,
        commitment=args.commitment,
        before_page=args.before_page,
        max_content_rating=args.max_content_rating,
        detail=args.detail,
        limit=args.limit,
    )
    if args.json:
        _print_json(result)
    else:
        print("\n".join(x for x in (result["dsl"], *_comments(result)) if x))
    return 0


@_with_reader
def _cmd_ach(args: argparse.Namespace, store: KBReader) -> int:
    hyps = _split_csv(args.hypotheses)
    if not hyps:
        raise IcebergServiceError("--hypotheses must list at least one Fact ID")
    dto = service.get_ach(
        store,
        hyps,
        diagnostic_only=args.diagnostic_only,
        **_scope(args),
    )
    if args.json:
        _print_json(dto.model_dump(mode="json"))
    else:
        print(service.format_ach_table(dto))
    return 0


@_with_store
def _cmd_branch_list(args: argparse.Namespace, store: KBStore) -> int:
    result = service.list_kb_branches(store)
    if args.json:
        _print_json(result)
    else:
        for b in result["branches"]:
            parent = b.get("parent_branch") or "-"
            print(f"{b['branch_id']}\tparent={parent}\tstatus={b.get('status', 'active')}")
    return 0


@_with_store
def _cmd_branch_create(args: argparse.Namespace, store: KBStore) -> int:
    result = service.create_kb_branch(store, args.name, from_branch=args.from_branch)
    if args.json:
        _print_json(result)
    else:
        print(f"Created branch {result['branch_id']} from {result['from_branch']}")
    return 0


@_with_store
def _cmd_diff(args: argparse.Namespace, store: KBStore) -> int:
    result = service.diff_branches(
        store,
        args.branch_a,
        args.branch_b,
        curves=args.curves,
        epistemic=args.epistemic,
        max_content_rating=args.max_content_rating,
    )
    if args.json:
        _print_json(result)
    else:
        print(f"Diff {args.branch_a} -> {args.branch_b}")
        print(f"  added ({len(result['added_ids'])}): {', '.join(result['added_ids'])}")
        print(f"  removed ({len(result['removed_ids'])}): {', '.join(result['removed_ids'])}")
        print(f"  changed ({len(result['changed_ids'])}): {', '.join(result['changed_ids'])}")
        if "curves_diff" in result:
            print(f"  curves changed: {len(result['curves_diff'])}")
        if "epistemic_diff" in result:
            print(f"  epistemic changed: {len(result['epistemic_diff'])}")
    return 0


@_with_store
def _cmd_merge(args: argparse.Namespace, store: KBStore) -> int:
    result = service.merge_kb_branch(
        store, args.source_branch, into_branch=args.into_branch, dry_run=args.dry_run
    )
    if args.json:
        _print_json(result)
    else:
        tag = "Dry-run merge OK" if result["dry_run"] else "Merged"
        print(
            f"{tag}: {result['source_branch']} -> {result['target_branch']} "
            f"[frontier={result['target_frontier']}]"
        )
    return 0


@_with_reader
def _cmd_mermaid(args: argparse.Namespace, store: KBReader) -> int:
    mmd = service.export_mermaid(
        store,
        view=args.view,
        cluster_id=args.cluster_id,
        center_id=args.center_id,
        hops=args.hops,
        max_nodes=args.max_nodes,
        direction=args.direction,
        **_scope(args),
    )
    if args.json:
        _print_json({"ok": True, "view": args.view, "mermaid": mmd})
    else:
        print(mmd)
    return 0


def _cmd_export(args: argparse.Namespace) -> int:
    if args.from_loro is not None:
        return _export_project(args)
    if args.out is not None or args.force:
        raise IcebergServiceError("--out and --force go with --from-loro", advice="Add --from-loro OLD.loro, or use -o")
    store = service.open_store(args.kb)
    data = service.export_kb(store, fmt=args.fmt, branch=args.branch, shallow=args.shallow)
    if args.output is not None:
        out_path = Path(args.output)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(data, bytes):
            out_path.write_bytes(data)
        else:
            out_path.write_text(data, encoding="utf-8")
        if args.json:
            _print_json({"ok": True, "format": args.fmt, "output": str(out_path), "bytes": len(data)})
        else:
            print(f"Exported {args.fmt} to {out_path}")
    else:
        if isinstance(data, bytes):
            sys.stdout.buffer.write(data)
        elif args.json:
            _print_json({"ok": True, "format": args.fmt, "content": data})
        else:
            sys.stdout.write(data)
            if data and not data.endswith("\n"):
                sys.stdout.write("\n")
    return 0


def _export_project(args: argparse.Namespace) -> int:
    if args.out is None or args.output is not None:
        raise IcebergServiceError("--from-loro writes a folder of text files", advice="Name the folder with --out DIR")
    result = service.export_project(args.from_loro, args.out, branch=args.branch, force=args.force)
    if args.json:
        _print_json(result)
        return 0
    print(f"Exported {result['records']} record(s) of {result['branch_id']} to {result['out']}")
    if result["changed_records"]:
        print(f"Not held whole: {', '.join(result['changed_records'])}")
    if result["other_branches"]:
        print(f"Branches left out: {', '.join(result['other_branches'])}. Export each with --branch NAME")
    print(f"Next: ikb check --as author --root {shlex.quote(result['out'])}, then commit the files")
    return 0


@_with_store
def _cmd_import(args: argparse.Namespace, store: KBStore) -> int:
    result = service.import_kb(store, args.file_path, fmt=args.fmt, branch=args.branch)
    if args.json:
        _print_json(result)
    else:
        print(f"Imported {result['format']} into {result['branch_id']} [frontier={result['frontier']}]")
    return 0


def _cmd_splice(args: argparse.Namespace) -> int:
    where = _prose_source(args, None if args.texts_json else _manuscript(args))
    edits = _load_json(args.edits)
    if isinstance(edits, dict):
        edits = edits.get("edits")
    if not isinstance(edits, list):
        raise IcebergServiceError("--edits must hold a JSON list of edits")
    result = service.splice_prose(edits, dry_run=args.dry_run, **where)
    if args.json or "texts" in result:
        _print_json(result)
    else:
        tag = "Would patch" if result["dry_run"] else "Patched"
        for doc, info in result["patched_docs"].items():
            print(f"{tag} {doc}: {info['edits']} edit(s)")
        for warning in result["warnings"]:
            print(f"Warning: {warning}", file=sys.stderr)
    return 0


def _cmd_rename_preview(args: argparse.Namespace) -> int:
    where = _prose_source(args, None if args.texts_json else _manuscript(args))
    result = service.preview_rename(args.old_name, args.new_name, **where)
    if args.json:
        _print_json(result)
    else:
        for e in result["edits"]:
            print(f"{e['doc_id']}:{e['start']}:{e['end']}\t{e['expected_old']} -> {e['new_text']}")
        for e in result["embedded"]:
            print(f"{e['doc_id']}:{e['start']}:{e['end']}\tnot renamed, inside a word: {e['context']!r}")
    return 0


@_with_reader
def _cmd_verify_agency(args: argparse.Namespace, store: KBReader) -> int:
    where = _prose_source(args, _home(store, Path.cwd()))
    result = service.verify_agency(store, branch=args.branch, **where)
    if args.json:
        _print_json(result)
    else:
        for row in result["locks"]:
            print(f"{'OK' if row['ok'] else 'FAIL'} {row['constraint_id']} locks {row['char_id']}")
            for c in row["checks"]:
                print("  " + " ".join(str(c[k]) for k in ("status", "reason", "record_id", "span_key") if c.get(k)))
        for c in result["ignored_constraints"]:
            print(f"ignored {c['constraint_id']}: {c['reason']}")
        if not result["locks"]:
            print("No committed hard contract locks speech")
    return 0 if result["ok"] else 2


@_with_reader
def _cmd_verify_spans(args: argparse.Namespace, store: KBReader) -> int:
    where = _prose_source(args, _home(store, Path.cwd()))
    if isinstance(store, TextKBStore) and (args.update_stamps or args.check_coverage):
        raise IcebergServiceError(
            "--update-stamps and --check-coverage are for a .loro store",
            advice="Use 'ikb stamp CHAPTER.md' after a review, and 'ikb check CHAPTER.md' to see what changed since",
        )
    result = service.verify_spans(
        store,
        doc_ids=args.doc_ids,
        branch=args.branch,
        report_untracked=args.report_untracked,
        update_stamps=args.update_stamps,
        check_coverage=args.check_coverage,
        **where,
    )
    if args.json:
        _print_json(result)
    else:
        print(", ".join(f"{n} {status}" for status, n in result["counts"].items()))
        for f in result["findings"]:
            print(f"{f['status']} ({f['reason']}): {f['record_id']} in {f['doc_id']}")
            if f.get("diff"):
                print(f["diff"])
            if deps := f.get("affected_dependents"):
                print(f"  dependents: {', '.join(deps)}{', …' if f['dependents_truncated'] else ''}")
        for u in result.get("untracked", ()):
            print(f"untracked: {u['doc_id']}:{u['start']}:{u['end']}\t{u['preview']}")
        if "stamped" in result:
            print(f"stamped {result['stamped']} document(s)")
        for g in result.get("coverage", {}).get("gaps", ()):
            print(f"coverage gap ({g['reason']}): {g['doc_id']}{':' + g['block_id'] if g['block_id'] else ''}")
    return 0 if result["ok"] else 2


# ---------------------------------------------------------------------------
# Parser Construction
# ---------------------------------------------------------------------------
def _add_prose_commands(sub: Any, common: argparse.ArgumentParser) -> None:
    prose = _texts_flag()

    p_spans = sub.add_parser("verify-spans", parents=[common, prose], help="Check KB source spans against live prose")
    p_spans.add_argument("--doc", dest="doc_ids", action="append", default=None, help="Check only this document")
    p_spans.add_argument("--report-untracked", action="store_true", default=False)
    p_spans.add_argument("--update-stamps", action="store_true", default=False, help="With --kb: stamp clean documents in stamps.json")
    p_spans.add_argument(
        "--check-coverage", action="store_true", default=False, help="With --kb: fail on documents changed since that stamp"
    )
    p_spans.set_defaults(handler=_cmd_verify_spans)

    p_agency = sub.add_parser(
        "verify-agency", parents=[common, prose], help="Check that locked speech is author-confirmed"
    )
    p_agency.set_defaults(handler=_cmd_verify_agency)

    p_splice = sub.add_parser("splice", parents=[common, prose], help="Apply exact edits to Markdown, all or none")
    p_splice.add_argument(
        "--edits",
        required=True,
        help="JSON file or '-': a list of {doc_id, start, end, expected_old, new_text}, or rename-preview output",
    )
    p_splice.add_argument("--dry-run", action="store_true", default=False)
    p_splice.set_defaults(handler=_cmd_splice)

    p_rename = sub.add_parser("rename-preview", parents=[common, prose], help="List whole-word edits for a rename")
    p_rename.add_argument("old_name")
    p_rename.add_argument("new_name")
    p_rename.set_defaults(handler=_cmd_rename_preview)


def build_parser() -> argparse.ArgumentParser:
    common = _common_flags()
    parser = _Parser(
        prog="ikb",
        description="Iceberg v0.7 CLI: check a story's facts for contradictions. Works on the .ikb files, and the fenced ikb "
        "blocks of .md files, in the project around the current folder. Commands marked [store] need --kb FILE.loro.",
    )
    parser.add_argument("--kb", default=None, help=_KB_HELP)
    parser.add_argument("--root", default=None, help=_ROOT_HELP)
    parser.add_argument("--branch", default="main", help="Branch ID (default: main)")
    parser.add_argument("--json", action="store_true", default=False, help="Output structured JSON")

    sub = parser.add_subparsers(dest="command", required=True)

    # 1. init & migrate
    p_init = sub.add_parser("init", parents=[common], help="[store] Create a new Loro KB file")
    p_init.add_argument("--pack", choices=("fiction", "core"), default="fiction")
    p_init.add_argument("--force", action="store_true", default=False, help="Overwrite existing KB")
    p_init.set_defaults(handler=_cmd_init)

    p_migrate = sub.add_parser("migrate", parents=[common], help="Copy a closed v0.5 or v0.6 project to v0.7")
    old_format = p_migrate.add_mutually_exclusive_group(required=True)
    for flag in MIGRATE_FLAGS.values():
        old_format.add_argument(flag, dest=flag, nargs=2, type=Path, metavar=("OLD.loro", "NEW.loro"))
    p_migrate.add_argument(
        "--default-commitment", choices=("promised", "ambient"), default="promised", help="For v0.5 threads"
    )
    p_migrate.set_defaults(handler=_cmd_migrate)

    # 2. node
    p_node = sub.add_parser("node", parents=[common], help="[store] Patch-style upsert of a node")
    p_node.add_argument("node_id", help="Node ID (e.g. c:alice, e:1, f:clue)")
    p_node.add_argument("--kind", choices=get_args(schema.NodeKind), default=None, help="Node kind (required on create)")
    p_node.add_argument("--set", dest="sets", action="append", default=[], metavar="KEY=VAL")
    p_node.add_argument("--doc", default=None, help="Source document ID (required with --quote)")
    p_node.add_argument("--quote", default=None, help="Source text quote")
    p_node.set_defaults(handler=_cmd_node)

    # 3. edge
    p_edge = sub.add_parser("edge", parents=[common], help="[store] Assert an edge between records")
    p_edge.add_argument("src", help="Source ID")
    rels = get_args(schema.EdgeRel)
    p_edge.add_argument("rel", choices=rels, metavar="rel", help=f"One of: {', '.join(rels)}")
    p_edge.add_argument("dst", help="Destination ID")
    p_edge.add_argument("--id", dest="edge_id", default=None, help="Explicit assertion ID (^...)")
    p_edge.add_argument("--props", default=None, help="JSON object of edge properties")
    p_edge.add_argument("--doc", default=None)
    p_edge.add_argument("--quote", default=None)
    p_edge.add_argument("--idempotency-key", default=None, help="Deterministic ID key for safe retries")
    p_edge.add_argument("--canon-status", choices=get_args(schema.CanonStatus), default="committed")
    p_edge.add_argument("--provenance", choices=get_args(schema.Provenance), default="model_inferred")
    p_edge.add_argument("--scaffolding", action="store_true", default=False, help="Temporary; see 'dismantle'")
    p_edge.set_defaults(handler=_cmd_edge)

    # 4. belief
    p_belief = sub.add_parser("belief", parents=[common], help="[store] Assert a character belief")
    p_belief.add_argument("holder", help="Holder Char ID")
    p_belief.add_argument("state", choices=get_args(schema.EpistemicState))
    p_belief.add_argument("target", help="Target node or assertion ID")
    p_belief.add_argument("--via", choices=get_args(schema.AcquisitionKind), required=True)
    p_belief.add_argument("--id", dest="belief_id", default=None)
    p_belief.add_argument("--source-event", default=None)
    p_belief.add_argument("--origin-event", default=None)
    p_belief.add_argument("--delivery", default=None)
    p_belief.add_argument("--modality", choices=("factual", "lens"), default="factual")
    p_belief.add_argument("--value", default=None, help="Optional belief value (JSON or string)")
    p_belief.add_argument("--doc", default=None)
    p_belief.add_argument("--quote", default=None)
    p_belief.add_argument("--canon-status", choices=get_args(schema.CanonStatus), default="committed")
    p_belief.add_argument("--provenance", choices=get_args(schema.Provenance), default="model_inferred")
    p_belief.add_argument("--scaffolding", action="store_true", default=False, help="Temporary; see 'dismantle'")
    p_belief.set_defaults(handler=_cmd_belief)

    # 5. delivery
    p_deliv = sub.add_parser("delivery", parents=[common], help="[store] Record an information delivery")
    p_deliv.add_argument("recipient", help="Recipient Char ID")
    p_deliv.add_argument("channel", choices=get_args(schema.DeliveryChannel))
    p_deliv.add_argument("--summary", required=True)
    p_deliv.add_argument("--id", dest="delivery_id", default=None)
    p_deliv.add_argument("--speech", default=None)
    p_deliv.add_argument("--event", default=None)
    p_deliv.add_argument("--fact", default=None)
    p_deliv.add_argument("--t-story", type=int, default=None)
    p_deliv.add_argument("--seq", type=int, default=0)
    p_deliv.add_argument("--addressed-to", default=None, help="Comma-separated Char IDs")
    p_deliv.add_argument("--doc", default=None)
    p_deliv.add_argument("--quote", default=None)
    p_deliv.add_argument("--canon-status", choices=get_args(schema.CanonStatus), default="committed")
    p_deliv.add_argument("--provenance", choices=get_args(schema.Provenance), default="model_inferred")
    p_deliv.add_argument("--scaffolding", action="store_true", default=False, help="Temporary; see 'dismantle'")
    p_deliv.set_defaults(handler=_cmd_delivery)

    # 6. reader
    p_reader = sub.add_parser("reader", parents=[common], help="[store] Assert reader knowledge")
    p_reader.add_argument("target", help="Target node or assertion ID")
    p_reader.add_argument("--id", dest="reader_id", default=None)
    p_reader.add_argument("--exposure", choices=get_args(schema.ExposureKind), default="prominent")
    p_reader.add_argument("--page", type=int, default=None)
    p_reader.add_argument("--narrator", default=None)
    p_reader.add_argument("--reliability", choices=get_args(schema.ReliabilityKind), default="reliable")
    p_reader.add_argument("--framing", default="")
    p_reader.add_argument("--omitted", action="store_true", default=False)
    p_reader.add_argument("--doc", default=None)
    p_reader.add_argument("--quote", default=None)
    p_reader.add_argument("--canon-status", choices=get_args(schema.CanonStatus), default="committed")
    p_reader.add_argument("--provenance", choices=get_args(schema.Provenance), default="model_inferred")
    p_reader.add_argument("--scaffolding", action="store_true", default=False, help="Temporary; see 'dismantle'")
    p_reader.set_defaults(handler=_cmd_reader)

    # 7. signal
    p_sig = sub.add_parser("signal", parents=[common], help="[store] Assert a dynamics signal")
    p_sig.add_argument("concept", help="Signal concept name")
    p_sig.add_argument("value", type=float, help="Numeric signal value")
    p_sig.add_argument("--id", dest="signal_id", default=None)
    p_sig.add_argument("--target", default=None)
    p_sig.add_argument("--page", type=int, default=None)
    p_sig.add_argument("--story", type=int, default=None)
    p_sig.add_argument("--phase", type=float, default=None)
    p_sig.add_argument("--phase-label", default="")
    p_sig.add_argument("--cycle", type=int, default=None)
    p_sig.add_argument("--note", default="")
    p_sig.add_argument("--secret", action="store_true", default=False)
    p_sig.add_argument("--doc", default=None)
    p_sig.add_argument("--quote", default=None)
    p_sig.add_argument("--canon-status", choices=get_args(schema.CanonStatus), default="committed")
    p_sig.add_argument("--provenance", choices=get_args(schema.Provenance), default="model_inferred")
    p_sig.add_argument("--scaffolding", action="store_true", default=False, help="Temporary; see 'dismantle'")
    p_sig.set_defaults(handler=_cmd_signal)

    # 8. retract / shelve / workshop / dismantle
    p_ret = sub.add_parser("retract", parents=[common], help="[store] Mark a record rejected and report dependents")
    p_ret.add_argument("record_id", help="Node or assertion ID to retract")
    p_ret.add_argument("--reason", default=None, help="Saved on the record")
    p_ret.set_defaults(handler=_cmd_set_aside)

    p_shelve = sub.add_parser("shelve", parents=[common], help="[store] Set a good idea aside for another place")
    p_shelve.add_argument("record_id", help="Node or assertion ID to shelve")
    p_shelve.add_argument("--reason", default=None, help="Saved on the record")
    p_shelve.set_defaults(handler=_cmd_set_aside)

    p_ws = sub.add_parser("workshop", parents=[common], help="[store] Shelved and rejected ideas")
    ws_sub = p_ws.add_subparsers(dest="workshop_cmd", required=True)
    p_ws_list = ws_sub.add_parser("list", parents=[common], help="List what was set aside and why")
    p_ws_list.add_argument("--status", choices=("shelved", "rejected"), default=None)
    p_ws_list.add_argument("--tags", default=None, help="Comma-separated; keeps nodes with any of them")
    p_ws_list.add_argument("--limit", type=int, default=50)
    _add_rating_flag(p_ws_list)
    p_ws_list.set_defaults(handler=_cmd_workshop_list)

    p_ws_rev = ws_sub.add_parser("revive", parents=[common], help="Bring a shelved or rejected record back")
    p_ws_rev.add_argument("record_id")
    p_ws_rev.add_argument("--status", choices=("tentative", "hypothetical", "committed"), default="tentative")
    p_ws_rev.add_argument("--reason", default=None, help="Replaces the old reason; without it the reason is cleared")
    p_ws_rev.set_defaults(handler=_cmd_workshop_revive)

    p_dis = sub.add_parser("dismantle", parents=[common], help="[store] Set aside scaffolding and all scaffolding on it")
    p_dis.add_argument("record_id", help="Scaffolding record to start from")
    p_dis.add_argument("--reason", default=None, help="Saved on every record taken down")
    p_dis.add_argument("--status", choices=("shelved", "rejected"), default="shelved")
    p_dis.add_argument("--dry-run", action="store_true", default=False)
    p_dis.set_defaults(handler=_cmd_dismantle)

    # 9. supersede
    p_sup = sub.add_parser("supersede", parents=[common], help="[store] Supersede a record with a replacement")
    p_sup.add_argument("old_id", help="Record ID to supersede")
    p_sup.add_argument("--with-json", default=None, help="Replacement JSON string or '-' for stdin")
    p_sup.add_argument("--new-id", default=None, help="Explicit replacement ID")
    p_sup.add_argument("--set", dest="sets", action="append", default=[], metavar="KEY=VAL")
    p_sup.add_argument("--doc", default=None)
    p_sup.add_argument("--quote", default=None)
    p_sup.set_defaults(handler=_cmd_supersede)

    # 10. apply
    p_app = sub.add_parser("apply", parents=[common], help="[store] Apply JSON WriteOpBatch or Line-DSL")
    p_app.add_argument("--format", dest="fmt", choices=("auto", "json", "dsl"), default="auto")
    p_app.add_argument("--file", dest="file_path", default=None, help="Read batch from file instead of stdin")
    p_app.add_argument("--dry-run", action="store_true", default=False)
    p_app.set_defaults(handler=_cmd_apply)

    # 11. check
    p_chk = sub.add_parser("check", parents=[common], help="Check the project for contradictions")
    p_chk.add_argument(
        "chapter", nargs="?", default=None, metavar="CHAPTER.md",
        help="Also list what changed in this chapter since its notes were stamped, and quotes it no longer holds",
    )
    p_chk.add_argument("--pack", choices=("fiction", "core"), default=None)
    p_chk.add_argument("--include-suppressed", action="store_true", default=False, help="Also list accepted warnings")
    _add_base_flags(p_chk)
    _add_format_flag(p_chk)
    p_chk.set_defaults(handler=_cmd_check)

    p_warn = sub.add_parser("warnings", parents=[common], help="List warnings, and the @allow line that accepts each")
    p_warn.add_argument("--suppressed", action="store_true", default=False, help="List the ones already accepted")
    _add_base_flags(p_warn)
    p_warn.set_defaults(handler=_cmd_warnings)

    p_stamp = sub.add_parser("stamp", parents=[common], help="Record that a chapter's notes were reviewed against it")
    p_stamp.add_argument("chapter", metavar="CHAPTER.md")
    p_stamp.add_argument("--page", type=int, default=None, help="The page the chapter ends on (kept from the last stamp)")
    p_stamp.add_argument(
        "--unchanged", action="store_true", default=False,
        help="You read the changed paragraphs, and no record needs to change",
    )
    p_stamp.set_defaults(handler=_cmd_stamp)

    p_fmt = sub.add_parser("fmt", parents=[common], help="Put .ikb files in canonical form")
    p_fmt.add_argument("paths", nargs="*", metavar="PATH", help="Files or folders (default: the whole project)")
    p_fmt.add_argument("--check", action="store_true", default=False, help="Change nothing; exit 2 if a file would change")
    p_fmt.set_defaults(handler=_cmd_fmt)

    # 12. pov
    p_pov = sub.add_parser("pov", parents=[common], help="Zero-leak POV snapshot or scene world packet")
    p_pov.add_argument("char_id", help="POV character ID")
    p_pov.add_argument("--place", default=None, help="Scene place ID (builds WorldViewPacket)")
    p_pov.add_argument("--chars", default=None, help="Comma-separated scene character IDs")
    _add_read_flags(p_pov)
    _add_detail_flag(p_pov)
    p_pov.add_argument("--limit", type=int, default=15)
    _add_format_flag(p_pov)
    p_pov.set_defaults(handler=_cmd_pov)

    # 13. find / clusters / expand / recall
    p_find = sub.add_parser("find", parents=[common], help="Search visible nodes")
    p_find.add_argument("query", help="Search query text")
    p_find.add_argument("--kinds", default=None, help="Comma-separated node kinds")
    p_find.add_argument("--limit", type=int, default=15)
    _add_projection_flags(p_find)
    p_find.set_defaults(handler=_cmd_find)

    p_cl = sub.add_parser("clusters", parents=[common], help="List clusters through a lens")
    p_cl.add_argument("--lens", choices=("place", "group", "arc"), default="place")
    p_cl.add_argument("--page-size", type=int, default=25)
    _add_projection_flags(p_cl)
    p_cl.set_defaults(handler=_cmd_clusters)

    p_exp = sub.add_parser("expand", parents=[common], help="Expand one cluster")
    p_exp.add_argument("cluster_id", help="Cluster ID")
    p_exp.add_argument("--kinds", default=None, help="Comma-separated node kinds")
    p_exp.add_argument("--limit", type=int, default=50)
    _add_projection_flags(p_exp)
    _add_quote_flag(p_exp)
    _add_detail_flag(p_exp)
    p_exp.set_defaults(handler=_cmd_expand)

    p_rec = sub.add_parser(
        "recall",
        parents=[common, _texts_flag()],
        help="One record with its quotes and the quotes that planted it",
    )
    p_rec.add_argument("record_id", help="Any record; the author view finds shelved and rejected ones too")
    _add_projection_flags(p_rec)
    _add_quote_flag(p_rec)
    p_rec.set_defaults(handler=_cmd_recall)

    # 14. slice
    p_sl = sub.add_parser("slice", parents=[common], help="Run a bounded typed graph slice")
    p_sl.add_argument("slice_name", choices=service.SLICE_NAMES)
    p_sl.add_argument("target_id", nargs="?", default=None)
    _add_read_flags(p_sl)
    _add_detail_flag(p_sl)
    p_sl.add_argument("--max-hops", type=int, default=None)
    p_sl.add_argument("--kind", default=None, help="Relation filter for 'relations' slice")
    p_sl.add_argument(
        "--commitment",
        choices=("promised", "ambient", "dropped", "all"),
        default=None,
        help="Which threads 'open_setups' lists (default: promised)",
    )
    p_sl.add_argument("--before-page", type=int, default=None, help="Latest planting deadline for 'needs_plant'")
    p_sl.add_argument("--limit", type=int, default=15)
    p_sl.set_defaults(handler=_cmd_slice)

    # 15. ach
    p_ach = sub.add_parser("ach", parents=[common], help="Heuer ACH diagnosticity matrix")
    p_ach.add_argument("--hypotheses", required=True, help="Comma-separated hypothesis Fact IDs")
    p_ach.add_argument("--diagnostic-only", action="store_true", default=False)
    _add_projection_flags(p_ach)
    p_ach.set_defaults(handler=_cmd_ach)

    # 16. branch
    p_br = sub.add_parser("branch", parents=[common], help="[store] Manage KB branches")
    br_sub = p_br.add_subparsers(dest="branch_cmd", required=True)
    p_br_list = br_sub.add_parser("list", parents=[common], help="List branches")
    p_br_list.set_defaults(handler=_cmd_branch_list)
    p_br_create = br_sub.add_parser("create", parents=[common], help="Create a new branch")
    p_br_create.add_argument("name", help="New branch ID")
    p_br_create.add_argument("--from", dest="from_branch", default="main", help="Parent branch ID")
    p_br_create.set_defaults(handler=_cmd_branch_create)

    # 17. diff
    p_diff = sub.add_parser("diff", parents=[common], help="[store] Diff two branches")
    p_diff.add_argument("branch_a")
    p_diff.add_argument("branch_b")
    p_diff.add_argument("--curves", action="store_true", default=False)
    p_diff.add_argument("--epistemic", action="store_true", default=False)
    _add_rating_flag(p_diff)
    p_diff.set_defaults(handler=_cmd_diff)

    # 18. merge
    p_merge = sub.add_parser("merge", parents=[common], help="[store] Strict 3-way semantic branch merge")
    p_merge.add_argument("source_branch", help="Source branch ID to merge")
    p_merge.add_argument("--into", dest="into_branch", default="main", help="Target branch ID")
    p_merge.add_argument("--dry-run", action="store_true", default=False)
    p_merge.set_defaults(handler=_cmd_merge)

    # 19. mermaid
    p_mmd = sub.add_parser("mermaid", parents=[common], help="Lossy zero-leak Mermaid export")
    p_mmd.add_argument("--view", choices=("cluster", "causal", "dynamics"), default="cluster")
    p_mmd.add_argument("--cluster", dest="cluster_id", default=None)
    p_mmd.add_argument("--center", dest="center_id", default=None)
    p_mmd.add_argument("--hops", type=int, default=2)
    p_mmd.add_argument("--max-nodes", type=int, default=35)
    p_mmd.add_argument("--direction", choices=("LR", "TD"), default="LR")
    _add_projection_flags(p_mmd)
    p_mmd.set_defaults(handler=_cmd_mermaid)

    # 20. export / import
    p_out = sub.add_parser("export", parents=[common], help="Export a .loro store")
    p_out.add_argument("--from-loro", default=None, metavar="OLD.loro", help="Make a text project of this store in --out")
    p_out.add_argument("--out", default=None, metavar="DIR", help="New folder for --from-loro")
    p_out.add_argument("--force", action="store_true", default=False, help="Export records that text would not hold whole")
    p_out.add_argument("--format", dest="fmt", choices=("jsonl", "dsl", "loro"), default="jsonl")
    p_out.add_argument("--shallow", action="store_true", default=False)
    p_out.add_argument("--output", "-o", default=None, help="Output file path")
    p_out.set_defaults(handler=_cmd_export)

    p_in = sub.add_parser("import", parents=[common], help="[store] Import KB records or Loro snapshot")
    p_in.add_argument("file_path", help="Path to .loro, .jsonl, or .dsl file")
    p_in.add_argument("--format", dest="fmt", choices=("auto", "loro", "jsonl", "dsl"), default="auto")
    p_in.set_defaults(handler=_cmd_import)

    # 21. mcp
    p_mcp = sub.add_parser("mcp", parents=[common], help="Start an MCP server on stdio (needs the [mcp] extra)")
    p_mcp.add_argument("--profile", choices=get_args(service.McpProfile), default="compact")
    lock = p_mcp.add_argument_group("locks", "What a pov-read server shows. Its callers can neither see nor change these.")
    lock.add_argument("--lock-mode", choices=("pov", "reader"), default=None)
    lock.add_argument("--lock-pov", default=None, metavar="CHAR_ID", help="Whose view (--lock-mode pov)")
    lock.add_argument("--lock-page", type=int, default=None, metavar="N", help="Last page the view may know of")
    lock.add_argument(
        "--lock-story", type=int, default=None, metavar="N",
        help="Last story time the character has lived through (--lock-mode pov)",
    )
    lock.add_argument("--include-quotes", action="store_true", default=False, help="Reader only: quote dated records")
    _add_rating_flag(lock)
    p_mcp.set_defaults(handler=_cmd_mcp)

    # 22. skill
    p_skill = sub.add_parser("skill", parents=[common], help="The bundled guide for agents")
    skill_sub = p_skill.add_subparsers(dest="skill_cmd", required=True)
    p_skill_path = skill_sub.add_parser(
        "path", parents=[common], help="Print the skill folder, to link into an agent's skills"
    )
    p_skill_path.set_defaults(handler=_cmd_skill_path)
    p_skill_show = skill_sub.add_parser("show", parents=[common], help="Print one page of the skill")
    p_skill_show.add_argument("page", nargs="?", choices=tuple(SKILL_PAGES), default="main")
    p_skill_show.set_defaults(handler=_cmd_skill_show)

    _add_prose_commands(sub, common)
    return parser


def main(argv: Sequence[str] | None = None) -> None:
    argv = sys.argv[1:] if argv is None else argv
    as_json = "--json" in argv
    try:
        args = build_parser().parse_args(argv)
        # `check` and `pov` spell it either way.
        args.json = as_json = args.json or getattr(args, "view", None) == "json"
        code = args.handler(args)
    except Exception as exc:
        code, payload = describe(exc)
        # A command line that does not parse still says how it wants its errors.
        if as_json:
            _print_json(payload)
        else:
            _print_failure(payload)
        raise SystemExit(code) from None
    raise SystemExit(code)


if __name__ == "__main__":
    main()
