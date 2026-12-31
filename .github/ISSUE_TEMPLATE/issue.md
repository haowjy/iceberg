---
name: Issue
about: Something goes wrong for writers, agents, or library callers, or is missing
---

<!-- Show the problem as it is on main, for a reader who knows nothing about
     this area. The PR that fixes it starts from these sections, which match
     PULL_REQUEST_TEMPLATE.md. Omit `## Benchmarks` when performance is not involved. -->

## Why

<!-- What goes wrong or is missing, who it hurts and how often, and what
     should be true instead. -->

## Examples

<!-- Show a concrete instance on main:
     - CLI / MCP / WASM bug: Setup (commit or `ikb --version`, minimal `.ikb`
       / `.md` files or `.loro` store), numbered steps or exact commands, and
       Expect (what main does vs. what it should do). Paste errors and output
       verbatim; if you couldn't reproduce it, say what you saw and tried.
     - Structural or refactor issue: a concrete before/after scenario showing
       how the current design breaks or what a caller/developer hits when
       touching it, and what should hold instead. -->

### <what goes wrong>

1. Setup: ...
2. ...
3. Expect: main ... It should ...

## Benchmarks

<!-- Optional: omit when performance is not involved.
     When it's slow, or the fix could change the speed of a CLI/WASM path: the
     machine, workload (e.g. chapter/record count), commit and method, then the
     timings. -->

## Where to start

<!-- The files and functions involved, and what you ruled out. -->

## Done when

<!-- The check or test that shows it's fixed. -->
