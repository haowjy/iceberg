"""Phase 3C: 7 public-domain familiar-media eyeball-eval pilot & Mermaid/ACH smoke suite."""

from __future__ import annotations

import json
import re
from pathlib import Path

import pytest

from iceberg import service, validator
from iceberg.clusters.tools import ViewQuery
from iceberg.projection_types import ProjectionKey
from iceberg.projections import project_snapshot
from iceberg.schema import CommitContext, Thread
from iceberg.store import LoroKBStore
from iceberg.viz_api import get_ach_matrix, to_mermaid

FIXTURES_DIR = Path(__file__).parent / "fixtures" / "familiar_media_pd"

PD_WORKS: tuple[tuple[str, str, bool], ...] = (
    ("frankenstein.json", "fiction", False),
    ("monte_cristo.json", "fiction", False),
    ("oedipus_rex.json", "fiction", False),
    ("odyssey.json", "fiction", True),
    ("julius_caesar.json", "fiction", False),
    ("napoleon_1812_waterloo.json", "fiction", True),
    ("chernobyl.json", "core", False),
)

_RAW_HTML_TAG_RE = re.compile(r"</?[A-Za-z][A-Za-z0-9]*(?:\s[^>]*)?>")


def _load_work(tmp_path: Path, filename: str, pack: str) -> tuple[LoroKBStore, dict]:
    raw = (FIXTURES_DIR / filename).read_text(encoding="utf-8")
    batch_data = json.loads(raw)
    assert 12 <= len(batch_data["ops"]) <= 25, f"{filename}: expected 12..25 ops, got {len(batch_data['ops'])}"

    kb_path = tmp_path / f"{Path(filename).stem}.loro"
    store = LoroKBStore(kb_path, pack=pack)  # type: ignore[arg-type]
    ctx = CommitContext(
        branch_id="main",
        max_provenance="author_stated",
        allow_trust_override=True,
        allow_formal_spec_write=False,
        allow_anachrony_exemption=False,
    )
    res = service.apply_batch(store, raw, fmt="json", branch="main", commit_ctx=ctx)
    return store, res


def _author_query(store: LoroKBStore) -> ViewQuery:
    return ViewQuery(
        projection=ProjectionKey(
            branch_id="main",
            frontier=store.head_frontier("main"),
            projection_mode="author",
        )
    )


@pytest.mark.parametrize(("filename", "pack", "has_signals"), PD_WORKS)
def test_pd_work_valid_and_mermaid_smoke(
    tmp_path: Path,
    filename: str,
    pack: str,
    has_signals: bool,
) -> None:
    store, res = _load_work(tmp_path, filename, pack)
    assert res["ok"] is True

    val = validator.validate_raw_maps(store.raw_maps("main"), pack=pack)  # type: ignore[arg-type]
    assert val.ok is True, f"{filename} validation errors: {val.errors}"
    assert len(val.errors) == 0

    query = _author_query(store)

    cluster_mmd = to_mermaid(store, query, view="cluster")
    assert cluster_mmd.strip()
    assert cluster_mmd.splitlines()[0].startswith("flowchart ")
    assert _RAW_HTML_TAG_RE.search(cluster_mmd) is None, f"Raw HTML tag in cluster mermaid for {filename}"

    causal_mmd = to_mermaid(store, query, view="causal")
    assert causal_mmd.strip()
    assert causal_mmd.splitlines()[0].startswith("flowchart ")
    assert _RAW_HTML_TAG_RE.search(causal_mmd) is None, f"Raw HTML tag in causal mermaid for {filename}"

    if has_signals:
        dyn_mmd = to_mermaid(store, query, view="dynamics")
        assert dyn_mmd.strip()
        assert dyn_mmd.splitlines()[0].startswith("xychart-beta")
        assert _RAW_HTML_TAG_RE.search(dyn_mmd) is None, f"Raw HTML tag in dynamics mermaid for {filename}"


def test_frankenstein_nested_frame_and_pov_redaction(tmp_path: Path) -> None:
    store, res = _load_work(tmp_path, "frankenstein.json", "fiction")
    assert res["ok"] is True

    frontier = store.head_frontier("main")
    author_snap = project_snapshot(
        store,
        ProjectionKey(branch_id="main", frontier=frontier, projection_mode="author"),
    )

    # 3-level nested frame_id: Walton -> Victor -> Creature
    outer = author_snap.nodes["e:walton_letters"]
    middle = author_snap.nodes["e:victor_recital"]
    inner = author_snap.nodes["e:creature_recital"]
    assert outer.frame_id is None
    assert middle.frame_id == "e:walton_letters"
    assert inner.frame_id == "e:victor_recital"

    # Thread.stakes present for author, redacted in POV projection
    thread_author = author_snap.nodes["t:wedding_night_threat"]
    assert isinstance(thread_author, Thread)
    assert thread_author.stakes is not None
    assert "c:elizabeth" in thread_author.stakes.at_risk

    pov_snap = project_snapshot(
        store,
        ProjectionKey(
            branch_id="main",
            frontier=frontier,
            projection_mode="pov",
            pov_char_id="c:victor",
        ),
    )
    thread_pov = pov_snap.nodes["t:wedding_night_threat"]
    assert isinstance(thread_pov, Thread)
    assert thread_pov.stakes is None
    assert thread_pov.closure_note == ""


def test_oedipus_dramatic_irony_zero_leak(tmp_path: Path) -> None:
    store, res = _load_work(tmp_path, "oedipus_rex.json", "fiction")
    assert res["ok"] is True

    frontier = store.head_frontier("main")
    reader_snap = project_snapshot(
        store,
        ProjectionKey(
            branch_id="main",
            frontier=frontier,
            projection_mode="reader",
            as_of_syuzhet_page=1,
        ),
    )
    assert "f:oedipus_killed_laius" in reader_snap.nodes

    pov_snap = project_snapshot(
        store,
        ProjectionKey(
            branch_id="main",
            frontier=frontier,
            projection_mode="pov",
            pov_char_id="c:oedipus",
        ),
    )
    assert "f:oedipus_killed_laius" not in pov_snap.nodes


def test_chernobyl_ach_ranking_warrants_and_diagnosticity(tmp_path: Path) -> None:
    store, res = _load_work(tmp_path, "chernobyl.json", "core")
    assert res["ok"] is True

    matrix = get_ach_matrix(
        store,
        _author_query(store),
        hypotheses=["f:hyp_operator_error", "f:hyp_rbmk_tip_effect"],
    )

    assert len(matrix.hypotheses) == 2
    assert matrix.hypotheses[0].hypothesis_id == "f:hyp_rbmk_tip_effect"
    assert matrix.hypotheses[0].contradicts_count == 0
    assert matrix.hypotheses[1].hypothesis_id == "f:hyp_operator_error"
    assert matrix.hypotheses[1].contradicts_count == 2

    rows_by_id = {row.evidence_id: row for row in matrix.rows}
    assert set(rows_by_id) == {
        "f:ev_az5_power_spike",
        "f:ev_ignalina_1983",
        "f:ev_test_ran_night",
    }

    # Diagnostic evidence differentiates hypotheses; night-shift test supports both (non-diagnostic).
    assert rows_by_id["f:ev_az5_power_spike"].diagnostic is True
    assert rows_by_id["f:ev_ignalina_1983"].diagnostic is True
    assert rows_by_id["f:ev_test_ran_night"].diagnostic is False

    # Warrant-on-Edge attached to AZ-5 -> RBMK tip effect cell.
    az5_cells = {c.hypothesis_id: c for c in rows_by_id["f:ev_az5_power_spike"].cells}
    assert az5_cells["f:hyp_rbmk_tip_effect"].state == "supports"
    assert az5_cells["f:hyp_rbmk_tip_effect"].warrant_ids == ("^w_rod_physics_on_az5",)
    assert az5_cells["f:hyp_operator_error"].state == "contradicts"
