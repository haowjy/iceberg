"""Run with meridian-iceberg 0.5.0 (6a063d9) to regenerate v05_migration/."""

from pathlib import Path
from tempfile import TemporaryDirectory

import iceberg_core

from iceberg import (
    AssertBeliefOp,
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    AssertSignalOp,
    BeliefAssertion,
    Char,
    CommitContext,
    Constraint,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
    LoroKBStore,
    Place,
    ReaderAssertion,
    RecordDeliveryOp,
    SetCanonStatusOp,
    SetFormalSpecOp,
    SignalAssertion,
    SupersedeOp,
    Thread,
    UpsertNodeOp,
    WriteOpBatch,
)
from iceberg.formal.runner import build_confirmed_formal_spec, is_formal_spec_stale
from iceberg.store import STORE_SCHEMA_VERSION


def build(store: LoroKBStore) -> None:
    def write(*ops, branch="main", **kw):
        batch = WriteOpBatch(ops=ops)
        result = store.commit(batch, CommitContext(branch_id=branch, **kw))
        assert result.ok, result.validation

    def edit(rid, text, branch="main"):
        write(UpsertNodeOp(node=Fact(id=rid, text=text)), branch=branch)

    rule = Constraint(id="k:door", name="Door rule", statement="Do not cross the locked door")
    write(
        *(
            UpsertNodeOp(node=node)
            for node in (
                rule,
                Place(id="p:hall", name="Hall"),
                Place(id="p:room", name="Room"),
                Char(id="c:ada", name="Ada"),
                Event(id="e:clue", summary="Ada spots the key", t_story=1, t_page=2, actors=("c:ada",)),
                Fact(id="f:main", text="Main's original reading"),
                Fact(id="f:other", text="Branch's original reading"),
                Fact(id="f:fork", text="An unedited reading"),
                Fact(id="f:old", text="First explanation"),
                Fact(id="f:rejected", text="An abandoned explanation", canon_status="tentative"),
                Thread(id="t:clue", summary="Find out where the key belongs"),
                Thread(id="t:parked", summary="Somebody sent a letter", status="parked", closure_note="For later"),
            )
        ),
        AssertEdgeOp(edge=EdgeAssertion(
            id="^door", rel="connected_to", src="p:hall", dst="p:room", props={"door": "locked"}
        )),
        RecordDeliveryOp(delivery=DeliveryRecord(
            id="^delivery", recipient_id="c:ada", event_id="e:clue",
            channel="visual_action", summary="Ada sees the key", t_story=1,
        )),
        AssertBeliefOp(belief=BeliefAssertion(
            id="^belief", holder="c:ada", target="e:clue", source_event="e:clue",
            delivery_id="^delivery", epistemic_state="knows_true", acquisition="observed",
        )),
        AssertReaderKnowledgeOp(assertion=ReaderAssertion(id="^reader", target="e:clue", revealed_at_page=2)),
        AssertSignalOp(signal=SignalAssertion(id="^signal", concept="surprise", target="e:clue", value=0.5)),
    )
    snap = store.snapshot()
    spec = build_confirmed_formal_spec(rule, snap, "core4.locked_door", {"side_a": "p:hall", "side_b": "p:room"})
    write(SetFormalSpecOp(target_id=rule.id, formal_spec=spec), allow_formal_spec_write=True)
    snap = store.snapshot()
    assert not is_formal_spec_stale(snap.nodes[rule.id], snap)

    # Both sides edit a different existing payload after the first fork.
    store.create_branch("early")
    edit("f:main", "Main's new reading")
    edit("f:other", "Branch's new reading", "early")
    write(
        SupersedeOp(target_id="f:old", replacement=Fact(id="f:new", text="A better explanation")),
        SetCanonStatusOp(target_id="f:rejected", canon_status="rejected"),
    )
    store.create_branch("later")
    edit("f:main", "Later's first reading", "later")
    assert store.merge_branch("later").ok
    edit("f:main", "Later's second reading", "later")
    store.create_branch("nested", from_branch="later")
    edit("f:nested", "A nested branch fact", "nested")
    assert store.merge_branch("nested", into_branch="later").ok

    # v0.5 ignores waiver_ref and permits a model-inferred exemption. The
    # v0.6 reference and contract rules should diagnose, not erase, the record.
    store.create_branch("legacy-waiver")
    write(
        UpsertNodeOp(node=Constraint(id="k:contract", name="Contract", statement="No breach", layer="contract",
                                     rigor="hard")),
        AssertEdgeOp(edge=EdgeAssertion(
            id="^exempt", rel="bound_by", src="e:clue", dst="k:contract", props={"exempt": True},
        )),
        AssertEdgeOp(edge=EdgeAssertion(
            id="^breach", rel="violates", src="e:clue", dst="k:contract", props={"waiver_ref": "f:missing"},
        )),
        branch="legacy-waiver",
    )


if __name__ == "__main__":
    assert STORE_SCHEMA_VERSION == "0.5.0" and iceberg_core.abi_version() == 3
    output = Path(__file__).with_name("v05_migration")
    (output / "branches").mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory() as tmp, LoroKBStore(Path(tmp) / "main.loro") as store:
        build(store)
        for entry in store.list_branches():
            branch = entry["branch_id"]
            path = output / ("main.loro" if branch == "main" else f"branches/{branch}.loro")
            path.write_bytes(store.export_loro_bytes(branch))
