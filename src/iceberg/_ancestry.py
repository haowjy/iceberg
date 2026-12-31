"""Which versions a branch version has taken in, and from that the base of a merge.

A version is a branch and a frontier on it. It has taken in its own earlier versions, the version its
branch forked from, every version merged into it, and whatever those had taken in. Frontiers of
different branches are compared only as Loro version vectors: a fork keeps its parent's operation IDs.

A replica may lack a branch's file or hold an old one. Then all that is known of a version is where its
branch forked; it may have taken in anything from the branches below. A merge that could turn on that stops.
"""

from __future__ import annotations

import json
from collections.abc import Iterable
from typing import TYPE_CHECKING, Any

import loro

from ._store_format import MAP_NAMES, Maps
from .store_loro import format_frontiers, parse_frontiers

if TYPE_CHECKING:
    from .store_loro import _Store

type Version = tuple[str, str]


class Ancestry:
    """Reads one locked store on behalf of a merge of `source`."""

    def __init__(self, store: _Store, registry: dict[str, dict[str, Any]], source: str) -> None:
        self._store = store
        self._registry = registry
        self._source = source
        self._docs: dict[str, loro.LoroDoc] = {}

    def _find(self, version: Version) -> tuple[loro.LoroDoc, loro.VersionVector] | None:
        """A document that holds this version, and its operations. The source's own document carries the
        history of the branches it descends from, so it can stand in for their files."""
        branch, frontier = version
        ids = parse_frontiers(self._store._native(branch, frontier))
        for name in (branch, self._source):
            if name not in self._docs:
                if (name != "main" and name not in self._registry) or not self._store._exists(name):
                    continue
                self._docs[name] = self._store._load(name)
            if (vv := self._docs[name].frontiers_to_vv(ids)) is not None:
                return self._docs[name], vv
        return None

    def _checkout(self, version: Version) -> loro.LoroDoc:
        doc, _ = self._find(version)
        return self._store._at(version[0], doc, version[1])

    def _parents(self, version: Version) -> list[Version]:
        if self._find(version) is not None:
            # The metadata as of that version: before the fork it is still the parent's.
            meta = self._checkout(version).get_map("meta").get_value()
        else:
            meta = self._registry.get(version[0])
            if meta is None:
                raise ValueError(
                    f"This merge needs the file of branch main as it was when it listed {version[0]}, but it is "
                    f"behind here. Bring the store's copy of main up to date, then merge again"
                )
        parents = list(json.loads(meta.get("merged_from_frontiers", "{}")).items())
        if meta.get("parent_branch"):
            parents.append((meta["parent_branch"], meta["fork_frontiers"]))
        return parents

    def _taken_in(self, *versions: Version) -> list[Version]:
        found, todo = [], [*versions]
        while todo:
            if (v := todo.pop()) not in found:
                found.append(v)
                todo += self._parents(v)
        return found

    def _all_of(self, versions: Iterable[Version]) -> loro.VersionVector:
        """Every operation of these versions that this replica knows of."""
        out = loro.VersionVector()
        for v in versions:
            if (found := self._find(v)) is not None:
                out.merge(found[1])
        return out

    def _is_below(self, branch: str, ancestor: str) -> bool:
        while branch != ancestor and branch in self._registry:
            branch = self._registry[branch]["parent_branch"]
        return branch == ancestor

    def _need(self, unread: Version, other: Version) -> None:
        """Stop if `unread` has no file here and might hold more of `other` than can be seen."""
        if self._find(unread) is None and self._is_below(other[0], unread[0]):
            branch, frontier = unread
            raise ValueError(
                f"This merge needs the file of branch {branch} at {frontier}, but it is missing or behind here. "
                f"Bring the store's copy of {branch} up to date, then merge again"
            )

    def merge_base(self, source: Version, target: Version) -> tuple[str, Maps]:
        """The newest version in the source's own history that the target has taken in, and what each
        record held when the two sides last agreed.

        Those differ when the source has itself merged a branch the target also took in: that branch can
        share a newer version. If several shared versions stand and none includes the others, a record
        they disagree on gets no base, so it conflicts unless both sides now read the same.
        """
        held = self._taken_in(target)
        taken = self._all_of(held)
        shared: list[tuple[Version, loro.VersionVector]] = []
        beyond: list[Version] = []
        seen: set[Version] = set()
        todo = [source]
        while todo:
            if (v := todo.pop()) in seen:
                continue
            seen.add(v)
            parents = self._parents(v)
            found = self._find(v)
            if found is None:
                beyond.append(v)
            else:
                doc, own = found
                vv = own.intersection(taken)
                common = (v[0], self._store._name(v[0], format_frontiers(doc.vv_to_frontiers(vv))))
                if not any(other.includes_vv(vv) for _, other in shared):
                    shared.append((common, vv))
                if not vv.includes_vv(own):
                    beyond.append(v)
                # What the shared version had taken in, both sides have.
                parents = [p for p in parents if p not in self._parents(common)]
            todo += parents
        settled = self._taken_in(*(v for v, _ in shared))
        for ours in beyond:
            for theirs in held:
                if ours not in settled and theirs not in settled:
                    self._need(ours, theirs)
                    self._need(theirs, ours)

        base = shared[0][0][1]
        if len(shared) > 1:
            whole = [self._all_of(self._taken_in(v)) for v, _ in shared]
            shared = [
                s for i, s in enumerate(shared)
                if not any(j != i and w.includes_vv(s[1]) for j, w in enumerate(whole))
            ]
        first, *rest = (
            {name: doc.get_map(name).get_value() for name in MAP_NAMES}
            for doc in (self._checkout(v) for v, _ in shared)
        )
        for maps in rest:
            for name, entries in maps.items():
                for rid, raw in entries.items():
                    # The store deletes no record, so a version without one only predates it.
                    if first[name].setdefault(rid, raw) != raw:
                        first[name][rid] = ""
        return base, {name: {r: v for r, v in entries.items() if v} for name, entries in first.items()}
