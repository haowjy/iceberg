"""Regenerate v06_migration/: uv run --no-project --with meridian-iceberg==0.6.1 python -P THIS_FILE."""

from pathlib import Path
from tempfile import TemporaryDirectory

import iceberg_core

from iceberg import Char, CommitContext, Fact, LoroKBStore, Thread, UpsertNodeOp, WriteOpBatch
from iceberg.store import STORE_SCHEMA_VERSION


def build(store: LoroKBStore) -> None:
    def write(*nodes, branch="main"):
        ops = tuple(UpsertNodeOp(node=node) for node in nodes)
        result = store.commit(WriteOpBatch(ops=ops), CommitContext(branch_id=branch))
        assert result.ok, result.validation

    write(
        Char(id="c:ada", name="Ada", social_role="Spy"),
        Fact(id="f:open", text="The bridge is out"),
        Fact(id="f:secret", text="Ada cut the ropes", secret=True),
        Thread(id="t:open", summary="Who will cross?", commitment="promised"),
        Thread(id="t:secret", summary="Will Ada be caught?", secret=True),
    )
    store.create_branch("draft")
    write(Fact(id="f:open", text="The bridge is mended"))
    write(Fact(id="f:secret", text="Ada burned the ropes", secret=True), branch="draft")


if __name__ == "__main__":
    assert STORE_SCHEMA_VERSION == "0.6.0" and iceberg_core.abi_version() == 4
    output = Path(__file__).with_name("v06_migration")
    (output / "branches").mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory() as tmp, LoroKBStore(Path(tmp) / "main.loro") as store:
        build(store)
        (output / "main.loro").write_bytes(store.export_loro_bytes("main"))
        (output / "branches" / "draft.loro").write_bytes(store.export_loro_bytes("draft"))
