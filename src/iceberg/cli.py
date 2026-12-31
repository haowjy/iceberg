"""The `iceberg` / `ikb` command line over `iceberg.service`."""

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
from .errors import IcebergServiceError, IcebergValidationError, describe
from .markdown import base_line, change_line, chapter_lines, check_brief, diagnostic_line, stamps_line, suppressed_line
from .store import KBReader, TextKBStore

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
    parser.add_argument("--story", type=int, default=None, help="Story-time cutoff (fabula)")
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
        help="Whose edits these are; only the author may open secrets or change what the author stated (default: agent)",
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
    """What a slice worked out, as `#` comment lines."""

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
        return json.loads(Path(path).read_bytes())
    except (OSError, ValueError) as exc:
        raise IcebergServiceError(f"Cannot read JSON from {path}: {exc}") from exc


def _prose_source(args: argparse.Namespace, default_root: str | Path | None) -> dict[str, Any]:
    if args.texts_json is None:
        return {"root": args.root or default_root}
    texts = _load_json(args.texts_json)
    if not isinstance(texts, dict):
        raise IcebergServiceError("--texts-json must hold a JSON object")
    return {"texts": texts}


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
        for change in payload.get("changes", ()):
            print(f"  {change_line(payload['doc_id'], change)}", file=out)
        _print_diagnostics(payload.get("diagnostics", ()), out)
        return
    errors = [d for d in payload["diagnostics"] if d["severity"] == "error"]
    _print_diagnostics(errors, out)
    if errors:
        print("Each rule and how to repair it: iceberg skill show errors", file=out)


def _with_reader(fn: Callable[[argparse.Namespace, KBReader], int]) -> Handler:
    def handler(args: argparse.Namespace) -> int:
        return fn(args, service.open_reader(args.kb, root=args.root))

    return handler


def _text_root(args: argparse.Namespace) -> Path:
    source = service.resolve_kb(args.kb, args.root)
    if not source.is_dir():
        raise IcebergServiceError(
            f"'ikb {args.command}' works on the text files of a project, not on {source}",
            advice="Leave out --kb and unset IKB_PATH, or copy the store to text with 'ikb export --from-loro'",
        )
    return source


# ---------------------------------------------------------------------------
# Command Handlers
# ---------------------------------------------------------------------------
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
            f"{result['suppressed_count']} suppressed"
        )
    return 0 if result["ok"] else 2


def _check_store(args: argparse.Namespace, store: KBReader) -> int:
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
    result = service.list_warnings(service.open_project(_text_root(args)), suppressed=args.suppressed, **_against(args))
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
                print(f"  to suppress it: {row['allow']}")
    print(base_line(result))
    return 0


def _cmd_stamp(args: argparse.Namespace) -> int:
    result = service.stamp_chapter(_text_root(args), args.chapter, page=args.page, unchanged=args.unchanged)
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
        offset=args.offset,
        **_scope(args),
    )
    if args.json:
        _print_json(result)
    else:
        for hit in result["nodes"]:
            print(f"{hit['node_id']}\t[{hit['kind']}]\t{hit['label']}")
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
def _cmd_mermaid(args: argparse.Namespace, store: KBReader) -> int:
    mmd = service.export_mermaid(
        store,
        view=args.view,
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


@_with_reader
def _cmd_verify_spans(args: argparse.Namespace, store: KBReader) -> int:
    where = _prose_source(args, _home(store, Path.cwd()))
    result = service.verify_spans(
        store,
        doc_ids=args.doc_ids,
        branch=args.branch,
        report_untracked=args.report_untracked,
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
    return 0 if result["ok"] else 2


# ---------------------------------------------------------------------------
# Parser Construction
# ---------------------------------------------------------------------------
def build_parser() -> argparse.ArgumentParser:
    common = _common_flags()
    parser = _Parser(
        prog="ikb",
        description="Iceberg v0.7 CLI: check a story's facts for contradictions. Works on the .ikb files, and the fenced ikb "
        "blocks of .md files, in the project around the current folder.",
    )
    parser.add_argument("--kb", default=None, help=_KB_HELP)
    parser.add_argument("--root", default=None, help=_ROOT_HELP)
    parser.add_argument("--branch", default="main", help="Branch ID (default: main)")
    parser.add_argument("--json", action="store_true", default=False, help="Output structured JSON")

    sub = parser.add_subparsers(dest="command", required=True)

    p_chk = sub.add_parser("check", parents=[common], help="Check the project for contradictions")
    p_chk.add_argument(
        "chapter", nargs="?", default=None, metavar="CHAPTER.md",
        help="Also list what changed in this chapter since its notes were stamped, and quotes it no longer holds",
    )
    p_chk.add_argument("--pack", choices=("fiction", "core"), default=None)
    p_chk.add_argument("--include-suppressed", action="store_true", default=False, help="Also list suppressed warnings")
    _add_base_flags(p_chk)
    _add_format_flag(p_chk)
    p_chk.set_defaults(handler=_cmd_check)

    p_warn = sub.add_parser("warnings", parents=[common], help="List warnings, and the @allow line that suppresses each")
    p_warn.add_argument("--suppressed", action="store_true", default=False, help="List warnings suppressed by @allow")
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

    p_pov = sub.add_parser("pov", parents=[common], help="Zero-leak POV snapshot or scene world packet")
    p_pov.add_argument("char_id", help="POV character ID")
    p_pov.add_argument("--place", default=None, help="Scene place ID (builds WorldViewPacket)")
    p_pov.add_argument("--chars", default=None, help="Comma-separated scene character IDs")
    _add_read_flags(p_pov)
    _add_detail_flag(p_pov)
    p_pov.add_argument("--limit", type=int, default=15)
    _add_format_flag(p_pov)
    p_pov.set_defaults(handler=_cmd_pov)

    p_find = sub.add_parser("find", parents=[common], help="Search visible nodes")
    p_find.add_argument("query", help="Search query text")
    p_find.add_argument("--kinds", default=None, help="Comma-separated node kinds")
    p_find.add_argument("--limit", type=int, default=15)
    p_find.add_argument("--offset", type=int, default=0, help="Skip the first N visible matches")
    _add_projection_flags(p_find)
    p_find.set_defaults(handler=_cmd_find)

    p_rec = sub.add_parser(
        "recall",
        parents=[common, _texts_flag()],
        help="One record with its quotes and the quotes that planted it",
    )
    p_rec.add_argument("record_id", help="Any record; the author view finds shelved and rejected ones too")
    _add_projection_flags(p_rec)
    _add_quote_flag(p_rec)
    p_rec.set_defaults(handler=_cmd_recall)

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

    p_mmd = sub.add_parser("mermaid", parents=[common], help="Lossy zero-leak Mermaid export")
    p_mmd.add_argument("--view", choices=get_args(service.View.__value__), default="cluster")
    p_mmd.add_argument("--center", dest="center_id", default=None)
    p_mmd.add_argument("--hops", type=int, default=2)
    p_mmd.add_argument("--max-nodes", type=int, default=35)
    p_mmd.add_argument("--direction", choices=("LR", "TD"), default="LR")
    _add_projection_flags(p_mmd)
    p_mmd.set_defaults(handler=_cmd_mermaid)

    p_out = sub.add_parser("export", parents=[common], help="Make a text project of one branch of a .loro store")
    p_out.add_argument("--from-loro", required=True, metavar="OLD.loro")
    p_out.add_argument("--out", required=True, metavar="DIR", help="New folder")
    p_out.add_argument("--force", action="store_true", default=False, help="Export records that text would not hold whole")
    p_out.set_defaults(handler=_cmd_export)

    p_mcp = sub.add_parser("mcp", parents=[common], help="Start an MCP server on stdio (needs the [mcp] extra)")
    p_mcp.add_argument("--profile", choices=get_args(service.McpProfile), default="read")
    lock = p_mcp.add_argument_group("locks", "What a pov-read server shows. Its callers can neither see nor change these.")
    lock.add_argument("--lock-mode", choices=("pov", "reader"), default=None)
    lock.add_argument("--lock-pov", default=None, metavar="CHAR_ID", help="Whose view (--lock-mode pov)")
    lock.add_argument("--lock-page", type=int, default=None, metavar="N", help="Last page the view may know of (syuzhet)")
    lock.add_argument(
        "--lock-story", type=int, default=None, metavar="N",
        help="Last story time the character has lived through (fabula; --lock-mode pov)",
    )
    lock.add_argument("--include-quotes", action="store_true", default=False, help="Reader only: quote dated records")
    _add_rating_flag(lock)
    p_mcp.set_defaults(handler=_cmd_mcp)

    p_skill = sub.add_parser("skill", parents=[common], help="The bundled guide for agents")
    skill_sub = p_skill.add_subparsers(dest="skill_cmd", required=True)
    p_skill_path = skill_sub.add_parser(
        "path", parents=[common], help="Print the skill folder, to link into an agent's skills"
    )
    p_skill_path.set_defaults(handler=_cmd_skill_path)
    p_skill_show = skill_sub.add_parser("show", parents=[common], help="Print one page of the skill")
    p_skill_show.add_argument("page", nargs="?", choices=tuple(SKILL_PAGES), default="main")
    p_skill_show.set_defaults(handler=_cmd_skill_show)

    p_spans = sub.add_parser(
        "verify-spans", parents=[common, _texts_flag()], help="Check KB source spans against live prose"
    )
    p_spans.add_argument("--doc", dest="doc_ids", action="append", default=None, help="Check only this document")
    p_spans.add_argument("--report-untracked", action="store_true", default=False)
    p_spans.set_defaults(handler=_cmd_verify_spans)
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
