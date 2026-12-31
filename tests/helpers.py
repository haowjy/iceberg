"""Building the stories tests read, from Line-DSL."""

from __future__ import annotations

from pathlib import Path

from iceberg import CommitContext, dsl_to_op_batch
from iceberg.store_loro import LoroKBStore

AUTHOR = CommitContext(
    max_provenance="author_stated", allow_trust_override=True, allow_anachrony_exemption=True
)


def put(store, text: str, ctx: CommitContext = AUTHOR):
    result = store.commit(dsl_to_op_batch(text), ctx)
    assert result.ok, result.diagnostics
    return store


def loro_kb(path: Path, *batches: str) -> Path:
    with LoroKBStore(path) as store:
        for batch in batches:
            put(store, batch)
    return path
