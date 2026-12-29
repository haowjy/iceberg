"""Which versions a branch version has taken in, and from that the base of a merge.

A version is a branch and a frontier on it. It has taken in its own earlier versions, the version its
branch forked from, every version merged into it, and whatever those had taken in. Frontiers of
different branches are compared only as Loro version vectors: a fork keeps its parent's operation IDs.
"""

from __future__ import annotations

import json
from typing import TYPE_CHECKING, Any

import loro

from ._store_format import MAP_NAMES, Maps, format_frontiers, parse_frontiers

if TYPE_CHECKING:
    from .store import _Store

type Version = tuple[str, str]


class Ancestry:
    """Reads one locked store on behalf of a merge of `source`, whose lineage is itself and its ancestors."""

    def __init__(
        self, store: _Store, registry: dict[str, dict[str, Any]], source: str, lineage: set[str]
    ) -> None:
        self._store = store
        self._registry = registry
        self._source = source
        self._lineage = lineage
        self._docs: dict[str, loro.LoroDoc] = {}

    def _doc(self, branch: str) -> loro.LoroDoc:
        if branch not in self._docs:
            self._docs[branch] = self._store._load(branch)
        return self._docs[branch]

    def _local(self, version: Version) -> loro.VersionVector | None:
        """Its own operations, if this replica has the branch and has caught up to that version."""
        branch, frontier = version
        if not self._store._exists(branch):
            return None
        return self._doc(branch).frontiers_to_vv(parse_frontiers(self._store._native(branch, frontier)))

    def _maps(self, version: Version) -> Maps:
        branch, frontier = version
        doc = self._store._at(branch, self._doc(branch), frontier)
        return {name: doc.get_map(name).get_value() for name in MAP_NAMES}

    def _parents(self, version: Version) -> list[Version]:
        branch, frontier = version
        if self._local(version) is not None:
            # The metadata as of that version: before the fork it is still the parent's.
            meta = self._store._at(branch, self._doc(branch), frontier).get_map("meta").get_value()
        else:
            meta = self._registry[branch]
        parents = list(json.loads(meta.get("merged_from_frontiers", "{}")).items())
        if meta.get("parent_branch"):
            parents.append((meta["parent_branch"], meta["fork_frontiers"]))
        return parents

    def _taken_in(self, version: Version) -> list[Version]:
        found, todo = [], [version]
        while todo:
            if (v := todo.pop()) not in found:
                found.append(v)
                todo += self._parents(v)
        return found

    def _vv(self, version: Version) -> loro.VersionVector:
        """Its own operations. What the source shares with a branch this replica has no copy of is that
        branch's fork point, unless the source descends from it."""
        branch, frontier = version
        vv = self._local(version)
        if vv is None:
            vv = self._doc(self._source).frontiers_to_vv(parse_frontiers(frontier))
        if vv is None and branch in self._lineage:
            raise ValueError(f"Merging {self._source} needs the file of branch {branch} at {frontier}")
        return loro.VersionVector() if vv is None else vv

    def _all_of(self, version: Version) -> loro.VersionVector:
        out = loro.VersionVector()
        for v in self._taken_in(version):
            out.merge(self._vv(v))
        return out

    def merge_base(self, source: Version, target: Version) -> tuple[str, Maps]:
        """The newest version in the source's own history that the target has taken in, and what each
        record held when the two sides last agreed.

        Those differ when the source has itself merged a branch the target also took in: that branch can
        share a newer version. If several shared versions stand and none includes the others, a record
        they disagree on gets no base, so it conflicts unless both sides now read the same.
        """
        taken = self._all_of(target)
        shared: list[tuple[Version, loro.VersionVector]] = []
        for branch, frontier in self._taken_in(source):
            if (own := self._local((branch, frontier))) is None:
                continue
            doc, vv = self._doc(branch), own.intersection(taken)
            if not any(other.includes_vv(vv) for _, other in shared):
                shared.append(((branch, self._store._name(branch, format_frontiers(doc.vv_to_frontiers(vv)))), vv))
        base = shared[0][0][1]
        if len(shared) > 1:
            whole = [self._all_of(v) for v, _ in shared]
            shared = [
                s for i, s in enumerate(shared)
                if not any(j != i and w.includes_vv(s[1]) for j, w in enumerate(whole))
            ]
        first, *rest = (self._maps(v) for v, _ in shared)
        for maps in rest:
            for name, entries in maps.items():
                for rid, raw in entries.items():
                    # The store deletes no record, so a version without one only predates it.
                    if first[name].setdefault(rid, raw) != raw:
                        first[name][rid] = ""
        return base, {name: {r: v for r, v in entries.items() if v} for name, entries in first.items()}
