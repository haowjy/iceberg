--------------------------- MODULE LoroKBStore ---------------------------
(*
  Formal TLA+ protocol specification for Iceberg v0.7's LoroKBStore
  concurrency, branching/merge, and CommitContext trust-boundary layer.

  Maps directly to:
    - src/iceberg/store_loro.py  (_Store.commit, create_branch, merge_branch, commit_loro_bytes)
    - src/iceberg/_ancestry.py   (merge base)
    - rust/iceberg-core/src/merge.rs       (3-way merge_map + conflict detection)
    - rust/iceberg-core/src/transaction.rs (CommitContext trust envelope)

  Concurrency model:
    - PeerReadHead(p, b) reads head[b] outside flock to capture expected_frontier.
    - Commit, CreateBranch, MergeBranch, and ImportLoro execute atomically under
      exclusive flock, so concurrent peers interleave unlocked reads against
      lock-serialized writes (the exact optimistic CAS race window).

  Safety invariants checked exhaustively by TLC:
    1. TypeOK                   -- state well-formedness
    2. NoSilentClobber          -- stale expected_frontier CAS always rejects without mutation
    3. NoDroppedOneSidedEdits   -- successful merge keeps every edit only one side
                                   has, judged from who wrote what, not from the base
    4. TrustBoundaryPreserved   -- untrusted agent cannot escalate provenance, edit
                                   formal specs, locked hashes or committed invariants,
                                   lower a visibility, bypass anachrony, overwrite higher provenance,
                                   or execute binary .loro import
    5. MonotonicFrontier        -- branch heads never regress
    6. MergeRecordsValid        -- merge records point to existing source versions
*)
EXTENDS Integers, FiniteSets, Sequences, TLC

CONSTANTS
    Peers,          \* e.g. {"p1", "p2"}
    Keys,           \* e.g. {"k1", "k2"}
    MaxFrontier,    \* e.g. 2 (bounds frontier ordinals for exhaustive TLC)
    MaxWrites       \* e.g. 3 (bounds commits, merges and imports over all branches)

Branches == {"main", "A", "B"}
TrustModes == {"agent", "author"}
None == "NONE"

\* Canonical record profiles covering every trust-boundary & merge-conflict class:
\*   NoRecord   -- absent / deleted
\*   NoBase     -- the shared versions disagree, so a merge has nothing to compare with
\*   RecAgent   -- model_inferred (prov=0), no formal spec, no anachrony
\*   RecAuthor  -- author_stated (prov=1), no formal spec, no anachrony
\*   RecFormal  -- author_stated (prov=1) + FormalRuleSpec or locked hashes
\*   RecAnach   -- author_stated (prov=1) + anachrony exemption
\*   RecInvariant -- committed invariant with model_inferred provenance (prov=0)
\*   RecGuarded -- model_inferred (prov=0) with a visibility the agent may not lower
\*                 (LoroKBStoreVisibility checks it; here it would multiply the states)
NoRecord     == [present |-> FALSE, prov |-> 0, formal |-> FALSE, anachrony |-> FALSE, invariant |-> FALSE, guarded |-> FALSE]
RecAgent     == [present |-> TRUE,  prov |-> 0, formal |-> FALSE, anachrony |-> FALSE, invariant |-> FALSE, guarded |-> FALSE]
RecAuthor    == [present |-> TRUE,  prov |-> 1, formal |-> FALSE, anachrony |-> FALSE, invariant |-> FALSE, guarded |-> FALSE]
RecFormal    == [present |-> TRUE,  prov |-> 1, formal |-> TRUE,  anachrony |-> FALSE, invariant |-> FALSE, guarded |-> FALSE]
RecAnach     == [present |-> TRUE,  prov |-> 1, formal |-> FALSE, anachrony |-> TRUE,  invariant |-> FALSE, guarded |-> FALSE]
RecInvariant == [present |-> TRUE,  prov |-> 0, formal |-> FALSE, anachrony |-> FALSE, invariant |-> TRUE, guarded |-> FALSE]
RecGuarded   == [present |-> TRUE,  prov |-> 0, formal |-> FALSE, anachrony |-> FALSE, invariant |-> FALSE, guarded |-> TRUE]

NoBase       == [present |-> FALSE, prov |-> -1, formal |-> FALSE, anachrony |-> FALSE, invariant |-> FALSE, guarded |-> FALSE]

PresentRecords == {RecAgent, RecAuthor, RecFormal, RecAnach, RecInvariant}
MaybeRecord == PresentRecords \cup {NoRecord}
MapState == [Keys -> MaybeRecord]

\* Restricted agent CommitContext vs author CommitContext (transaction.rs:CommitContext)
MaxProv(trust) == IF trust = "author" THEN 1 ELSE 0
AllowOverride(trust) == trust = "author"
AllowFormal(trust) == trust = "author"
AllowAnachrony(trust) == trust = "author"

EmptyMap == [k \in Keys |-> NoRecord]

\* Compact transition violation tags (empty in all valid states -> zero state-space bloat)
ViolationTags == {"clobber", "dropped_one_sided", "trust_breach", "frontier_regress"}

VARIABLES
    branchExists,   \* [Branches -> BOOLEAN]
    parentBranch,   \* [Branches -> Branches \cup {None}]
    forkFrontier,   \* [Branches -> 0..MaxFrontier]
    mergeOf,        \* [Branches -> [0..MaxFrontier -> Version]] (the source version a merge took in)
    head,           \* [Branches -> 0..MaxFrontier]
    history,        \* [Branches -> [0..MaxFrontier -> MapState]]
    peerRead,       \* [Peers -> [active: BOOLEAN, branch: Branches, expected: 0..MaxFrontier]]
    violated        \* SUBSET ViolationTags (must remain {} in every reachable state)

vars == <<
    branchExists, parentBranch, forkFrontier, mergeOf,
    head, history, peerRead, violated
>>

\* ---------------------------------------------------------------------------
\* Helper operators matching transaction.rs & merge.rs
\* ---------------------------------------------------------------------------

RecordTrustOk(oldRec, newRec, trust) ==
    IF newRec = oldRec THEN TRUE
    ELSE IF (oldRec.invariant \/ newRec.invariant) /\ ~AllowOverride(trust) THEN FALSE
    ELSE IF ~newRec.present THEN
        /\ (oldRec.prov <= MaxProv(trust) \/ AllowOverride(trust))
        /\ (~oldRec.formal \/ AllowFormal(trust))
    ELSE
        /\ newRec.prov <= MaxProv(trust)
        /\ (~newRec.anachrony \/ AllowAnachrony(trust))
        /\ IF ~oldRec.present THEN
               (~newRec.formal \/ AllowFormal(trust))
           ELSE
               /\ ((newRec.formal = oldRec.formal) \/ AllowFormal(trust))
               /\ ((newRec.prov >= oldRec.prov) \/ AllowOverride(trust))
               /\ ((oldRec.guarded => newRec.guarded) \/ AllowOverride(trust))

MapTrustOk(beforeMap, afterMap, trust) ==
    \A k \in Keys: RecordTrustOk(beforeMap[k], afterMap[k], trust)

\* Independent post-condition check for untrusted agent transitions
AgentPostconditionOk(kind, beforeMap, afterMap) ==
    /\ kind # "import"
    /\ \A k \in Keys:
           (beforeMap[k].invariant \/ afterMap[k].invariant) => afterMap[k] = beforeMap[k]
    /\ \A k \in Keys:
           IF afterMap[k] = beforeMap[k] THEN TRUE
           ELSE IF ~afterMap[k].present THEN
               /\ beforeMap[k].prov = 0
               /\ ~beforeMap[k].formal
           ELSE
               /\ afterMap[k].prov = 0
               /\ ~afterMap[k].anachrony
               /\ IF ~beforeMap[k].present THEN
                      ~afterMap[k].formal
                  ELSE
                      /\ afterMap[k].formal = beforeMap[k].formal
                      /\ beforeMap[k].prov = 0
                      /\ (beforeMap[k].guarded => afterMap[k].guarded)

\* 3-way merge conflict predicate from rust/iceberg-core/src/merge.rs:merge_map
KeyHasConflict(baseMap, targetMap, branchMap, k) ==
    /\ branchMap[k] # baseMap[k]
    /\ branchMap[k] # targetMap[k]
    /\ targetMap[k] # baseMap[k]

HasAnyKeyConflict(baseMap, targetMap, branchMap) ==
    \E k \in Keys: KeyHasConflict(baseMap, targetMap, branchMap, k)

MergedMap(baseMap, targetMap, branchMap) ==
    [k \in Keys |->
        IF branchMap[k] = baseMap[k] \/ branchMap[k] = targetMap[k]
        THEN targetMap[k]
        ELSE IF targetMap[k] = baseMap[k]
        THEN branchMap[k]
        ELSE targetMap[k]
    ]

\* A version is <<branch, ordinal>>. Version 0 of a branch holds what its parent held at the fork.
NoVersion == <<"none", -1>>

Parents(v) ==
    LET b == v[1]
        h == v[2]
    IN (IF h > 0 THEN {<<b, h - 1>>}
        ELSE IF parentBranch[b] = None THEN {}
        ELSE {<<parentBranch[b], forkFrontier[b]>>})
       \cup (IF mergeOf[b][h] = NoVersion THEN {} ELSE {mergeOf[b][h]})

RECURSIVE TakenIn(_)
TakenIn(v) == {v} \cup UNION {TakenIn(p): p \in Parents(v)}

MapAt(v) == history[v[1]][v[2]]

\* Merge base (_ancestry.py:merge_base): the newest versions both sides have taken in.
MergeBaseMap(dst, src) ==
    LET shared == TakenIn(<<dst, head[dst]>>) \cap TakenIn(<<src, head[src]>>)
        newest == {v \in shared: \A u \in shared \ {v}: v \notin TakenIn(u)}
        one == CHOOSE v \in newest: TRUE
    IN [k \in Keys |->
           IF \A v \in newest: MapAt(v)[k] = MapAt(one)[k] THEN MapAt(one)[k] ELSE NoBase]

\* The commits and imports that wrote k in anything v has taken in. No base is involved.
Edits(v, k) ==
    {w \in TakenIn(v):
        /\ w[2] > 0
        /\ mergeOf[w[1]][w[2]] = NoVersion
        /\ MapAt(w)[k] # MapAt(<<w[1], w[2] - 1>>)[k]}

\* If only one side has edited k beyond what the other has taken in, that side's value stands.
\* If both have, the merge may refuse, or keep either value when the other side's edits cancel out.
OneSidedEditsPreserved(dst, src, afterMap) ==
    LET d == <<dst, head[dst]>>
        s == <<src, head[src]>>
    IN \A k \in Keys:
        LET dstEdits == Edits(d, k)
            srcEdits == Edits(s, k)
        IN /\ (dstEdits \subseteq srcEdits => afterMap[k] = MapAt(s)[k])
           /\ (srcEdits \subseteq dstEdits => afterMap[k] = MapAt(d)[k])

\* Ancestor lineage walk (store_loro.py:merge_branch)
IsAncestor(dst, src) ==
    /\ branchExists[dst]
    /\ branchExists[src]
    /\ src # dst
    /\ \/ parentBranch[src] = dst
       \/ (parentBranch[src] # None /\ parentBranch[parentBranch[src]] = dst)

\* Transition audit helper
TransitionViolations(kind, ok, trust, expected, hBefore, hAfter, beforeMap, afterMap) ==
    (IF expected # hBefore /\ (ok \/ hAfter # hBefore \/ afterMap # beforeMap)
     THEN {"clobber"} ELSE {})
    \cup
    (IF ok /\ trust = "agent" /\ ~AgentPostconditionOk(kind, beforeMap, afterMap)
     THEN {"trust_breach"} ELSE {})
    \cup
    (IF hAfter < hBefore
     THEN {"frontier_regress"} ELSE {})

\* ---------------------------------------------------------------------------
\* Initial State
\* ---------------------------------------------------------------------------

Init ==
    /\ branchExists = [b \in Branches |-> b = "main"]
    /\ parentBranch = [b \in Branches |-> None]
    /\ forkFrontier = [b \in Branches |-> 0]
    /\ mergeOf = [b \in Branches |-> [i \in 0..MaxFrontier |-> NoVersion]]
    /\ head = [b \in Branches |-> 0]
    /\ history = [b \in Branches |-> [i \in 0..MaxFrontier |-> EmptyMap]]
    /\ peerRead = [p \in Peers |-> [active |-> FALSE, branch |-> "main", expected |-> 0]]
    /\ violated = {}

\* ---------------------------------------------------------------------------
\* Actions
\* ---------------------------------------------------------------------------

\* 1. Peer reads branch head frontier outside flock (captures expected_frontier for CAS)
PeerReadHead(p, b) ==
    /\ branchExists[b]
    /\ ~peerRead[p].active
    /\ head[b] < MaxFrontier
    /\ head["main"] + head["A"] + head["B"] < MaxWrites
    /\ peerRead' = [peerRead EXCEPT ![p] = [active |-> TRUE, branch |-> b, expected |-> head[b]]]
    /\ UNCHANGED <<branchExists, parentBranch, forkFrontier, mergeOf, head, history, violated>>

\* 2. Commit under exclusive flock with frontier CAS + CommitContext trust check
Commit(p, b, k, newRec, trust, useCas) ==
    /\ branchExists[b]
    /\ (~useCas \/ (peerRead[p].active /\ peerRead[p].branch = b))
    /\ LET h == head[b]
           expected == IF useCas THEN peerRead[p].expected ELSE h
           before == history[b][h]
           after == [before EXCEPT ![k] = newRec]
           casOk == expected = h
           trustOk == MapTrustOk(before, after, trust)
           canCommit == casOk /\ trustOk /\ h < MaxFrontier /\ after # before
           hAfter == IF canCommit THEN h + 1 ELSE h
           finalMap == IF canCommit THEN after ELSE before
       IN
       /\ IF canCommit THEN
              /\ head' = [head EXCEPT ![b] = h + 1]
              /\ history' = [history EXCEPT ![b][h + 1] = after]
          ELSE
              UNCHANGED <<head, history>>
       /\ violated' = violated \cup TransitionViolations(
              "commit", canCommit, trust, expected, h, hAfter, before, finalMap)
       /\ peerRead' = IF useCas THEN [peerRead EXCEPT ![p].active = FALSE] ELSE peerRead
       /\ UNCHANGED <<branchExists, parentBranch, forkFrontier, mergeOf>>

\* 3. Create nested/chained branch (main -> A, A -> B, or main -> B) under flock
CreateBranch(child, parent) ==
    /\ child # "main"
    /\ ~branchExists[child]
    /\ branchExists[parent]
    /\ (child = "A" => parent = "main")
    /\ (child = "B" => parent \in {"main", "A"})
    /\ LET ph == head[parent]
           snap == history[parent][ph]
       IN
       /\ branchExists' = [branchExists EXCEPT ![child] = TRUE]
       /\ parentBranch' = [parentBranch EXCEPT ![child] = parent]
       /\ forkFrontier' = [forkFrontier EXCEPT ![child] = ph]
       /\ head' = [head EXCEPT ![child] = 0]
       /\ history' = [history EXCEPT ![child][0] = snap]
       /\ UNCHANGED <<mergeOf, peerRead, violated>>

\* 4. Strict 3-way semantic merge under flock (store_loro.py:merge_branch + merge.rs:plan_merge)
MergeBranch(p, src, dst, trust, useCas) ==
    /\ IsAncestor(dst, src)
    /\ (~useCas \/ (peerRead[p].active /\ peerRead[p].branch = dst))
    /\ LET dstH == head[dst]
           srcH == head[src]
           expected == IF useCas THEN peerRead[p].expected ELSE dstH
           base == MergeBaseMap(dst, src)
           before == history[dst][dstH]
           srcMap == history[src][srcH]
           merged == MergedMap(base, before, srcMap)
           casOk == expected = dstH
           noConflict == ~HasAnyKeyConflict(base, before, srcMap)
           trustOk == MapTrustOk(before, merged, trust)
           canMerge == casOk /\ noConflict /\ trustOk /\ dstH < MaxFrontier
           hAfter == IF canMerge THEN dstH + 1 ELSE dstH
           finalMap == IF canMerge THEN merged ELSE before
       IN
       /\ IF canMerge THEN
              /\ head' = [head EXCEPT ![dst] = dstH + 1]
              /\ history' = [history EXCEPT ![dst][dstH + 1] = merged]
              /\ mergeOf' = [mergeOf EXCEPT ![dst][dstH + 1] = <<src, srcH>>]
          ELSE
              UNCHANGED <<head, history, mergeOf>>
       /\ violated' = violated \cup TransitionViolations(
              "merge", canMerge, trust, expected, dstH, hAfter, before, finalMap)
              \cup (IF canMerge /\ ~OneSidedEditsPreserved(dst, src, merged)
                    THEN {"dropped_one_sided"} ELSE {})
       /\ peerRead' = IF useCas THEN [peerRead EXCEPT ![p].active = FALSE] ELSE peerRead
       /\ UNCHANGED <<branchExists, parentBranch, forkFrontier>>

\* 5. Binary .loro import under flock (store_loro.py:commit_loro_bytes). Live replication between trusted
\* peers (import_loro_bytes) takes no context and is not modelled.
ImportLoro(p, b, k, incomingRec, trust, useCas) ==
    /\ branchExists[b]
    /\ (~useCas \/ (peerRead[p].active /\ peerRead[p].branch = b))
    /\ incomingRec.present
    /\ LET h == head[b]
           expected == IF useCas THEN peerRead[p].expected ELSE h
           before == history[b][h]
           after == [before EXCEPT ![k] = incomingRec]
           canImport == (trust = "author") /\ expected = h /\ h < MaxFrontier /\ after # before
           hAfter == IF canImport THEN h + 1 ELSE h
           finalMap == IF canImport THEN after ELSE before
       IN
       /\ IF canImport THEN
              /\ head' = [head EXCEPT ![b] = h + 1]
              /\ history' = [history EXCEPT ![b][h + 1] = after]
          ELSE
              UNCHANGED <<head, history>>
       /\ violated' = violated \cup TransitionViolations(
              "import", canImport, trust, expected, h, hAfter, before, finalMap)
       /\ peerRead' = IF useCas THEN [peerRead EXCEPT ![p].active = FALSE] ELSE peerRead
       /\ UNCHANGED <<branchExists, parentBranch, forkFrontier, mergeOf>>

\* ---------------------------------------------------------------------------
\* Next-State Relation
\* ---------------------------------------------------------------------------

Next ==
    \/ \E p \in Peers, b \in Branches: PeerReadHead(p, b)
    \/ \E p \in Peers, b \in Branches, k \in Keys, r \in MaybeRecord, t \in TrustModes, cas \in BOOLEAN:
           Commit(p, b, k, r, t, cas)
    \/ \E child \in {"A", "B"}, parent \in {"main", "A"}:
           CreateBranch(child, parent)
    \/ \E p \in Peers, src \in {"A", "B"}, dst \in {"main", "A"}, t \in TrustModes, cas \in BOOLEAN:
           MergeBranch(p, src, dst, t, cas)
    \/ \E p \in Peers, b \in Branches, k \in Keys, r \in PresentRecords, t \in TrustModes, cas \in BOOLEAN:
           ImportLoro(p, b, k, r, t, cas)

Spec == Init /\ [][Next]_vars

\* Bound total writes across branches for fast exhaustive TLC while preserving
\* concurrent CAS races, nested main -> A -> B merges, and incremental re-merges.
StateBound == head["main"] + head["A"] + head["B"] <= MaxWrites

Sym == Permutations(Peers) \cup Permutations(Keys)

\* ---------------------------------------------------------------------------
\* Safety Invariants
\* ---------------------------------------------------------------------------

TypeOK ==
    /\ branchExists \in [Branches -> BOOLEAN]
    /\ branchExists["main"] = TRUE
    /\ parentBranch \in [Branches -> Branches \cup {None}]
    /\ forkFrontier \in [Branches -> 0..MaxFrontier]
    /\ head \in [Branches -> 0..MaxFrontier]
    /\ \A b \in Branches: \A h \in 0..MaxFrontier:
           mergeOf[b][h] \in {NoVersion} \cup (Branches \X (0..MaxFrontier))
    /\ violated \subseteq ViolationTags

NoSilentClobber ==
    "clobber" \notin violated

NoDroppedOneSidedEdits ==
    "dropped_one_sided" \notin violated

TrustBoundaryPreserved ==
    "trust_breach" \notin violated

MonotonicFrontier ==
    "frontier_regress" \notin violated

MergeRecordsValid ==
    \A dst \in Branches: \A h \in 0..MaxFrontier:
        LET m == mergeOf[dst][h] IN
        m # NoVersion =>
            /\ h <= head[dst]
            /\ branchExists[m[1]]
            /\ m[2] <= head[m[1]]

=============================================================================
