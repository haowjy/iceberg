--------------------------- MODULE LoroKBStore ---------------------------
(*
  Formal TLA+ protocol specification for Iceberg v0.6's LoroKBStore
  concurrency, branching/merge, and CommitContext trust-boundary layer.

  Maps directly to:
    - src/iceberg/store.py       (_Store.commit, create_branch, merge_branch, import_loro_bytes)
    - src/iceberg/service.py     (author-trust gate on binary .loro import)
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
    3. NoDroppedOneSidedEdits   -- successful 3-way merge preserves all one-sided edits
    4. TrustBoundaryPreserved   -- untrusted agent cannot escalate provenance, edit
                                   formal specs, locked hashes or committed invariants,
                                   bypass anachrony, overwrite higher provenance,
                                   or execute binary .loro import
    5. MonotonicFrontier        -- branch heads never regress
    6. MergedFromTrackingValid  -- merged_from_frontiers points to valid source frontiers
*)
EXTENDS Integers, FiniteSets, Sequences, TLC

CONSTANTS
    Peers,          \* e.g. {"p1", "p2"}
    Keys,           \* e.g. {"k1", "k2"}
    MaxFrontier     \* e.g. 2 (bounds frontier ordinals for exhaustive TLC)

Branches == {"main", "A", "B"}
TrustModes == {"agent", "author"}
None == "NONE"

\* Canonical record profiles covering every trust-boundary & merge-conflict class:
\*   NoRecord   -- absent / deleted
\*   RecAgent   -- model_inferred (prov=0), no formal spec, no anachrony
\*   RecAuthor  -- author_stated (prov=1), no formal spec, no anachrony
\*   RecFormal  -- author_stated (prov=1) + FormalRuleSpec or locked hashes
\*   RecAnach   -- author_stated (prov=1) + anachrony exemption
\*   RecInvariant -- committed invariant with model_inferred provenance (prov=0)
NoRecord     == [present |-> FALSE, prov |-> 0, formal |-> FALSE, anachrony |-> FALSE, invariant |-> FALSE]
RecAgent     == [present |-> TRUE,  prov |-> 0, formal |-> FALSE, anachrony |-> FALSE, invariant |-> FALSE]
RecAuthor    == [present |-> TRUE,  prov |-> 1, formal |-> FALSE, anachrony |-> FALSE, invariant |-> FALSE]
RecFormal    == [present |-> TRUE,  prov |-> 1, formal |-> TRUE,  anachrony |-> FALSE, invariant |-> FALSE]
RecAnach     == [present |-> TRUE,  prov |-> 1, formal |-> FALSE, anachrony |-> TRUE,  invariant |-> FALSE]
RecInvariant == [present |-> TRUE,  prov |-> 0, formal |-> FALSE, anachrony |-> FALSE, invariant |-> TRUE]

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
    forkMap,        \* [Branches -> MapState]
    mergedFrom,     \* [Branches -> [Branches -> (-1)..MaxFrontier]] (-1 = never merged)
    head,           \* [Branches -> 0..MaxFrontier]
    history,        \* [Branches -> [0..MaxFrontier -> MapState]]
    peerRead,       \* [Peers -> [active: BOOLEAN, branch: Branches, expected: 0..MaxFrontier]]
    violated        \* SUBSET ViolationTags (must remain {} in every reachable state)

vars == <<
    branchExists, parentBranch, forkFrontier, forkMap,
    mergedFrom, head, history, peerRead, violated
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

OneSidedEditsPreserved(baseMap, beforeMap, branchMap, afterMap) ==
    \A k \in Keys:
        /\ ((branchMap[k] # baseMap[k] /\ beforeMap[k] = baseMap[k])
            => afterMap[k] = branchMap[k])
        /\ ((beforeMap[k] # baseMap[k] /\ branchMap[k] = baseMap[k])
            => afterMap[k] = beforeMap[k])

\* Ancestor lineage walk (store.py:549-560)
IsAncestor(dst, src) ==
    /\ branchExists[dst]
    /\ branchExists[src]
    /\ src # dst
    /\ \/ parentBranch[src] = dst
       \/ (parentBranch[src] # None /\ parentBranch[parentBranch[src]] = dst)

DirectChild(dst, src) ==
    IF parentBranch[src] = dst THEN src ELSE parentBranch[src]

\* Base snapshot resolution (store.py:567-569)
MergeBaseMap(dst, src) ==
    LET dc == DirectChild(dst, src)
    IN IF mergedFrom[dst][src] >= 0 THEN
           history[src][mergedFrom[dst][src]]
       ELSE IF mergedFrom[dst][dc] >= 0 THEN
           history[dc][mergedFrom[dst][dc]]
       ELSE
           forkMap[dc]

\* Transition audit helper
TransitionViolations(kind, ok, trust, expected, hBefore, hAfter, baseMap, beforeMap, branchMap, afterMap) ==
    (IF kind \in {"commit", "merge"} /\ expected # hBefore /\ (ok \/ hAfter # hBefore \/ afterMap # beforeMap)
     THEN {"clobber"} ELSE {})
    \cup
    (IF kind = "merge" /\ ok /\ ~OneSidedEditsPreserved(baseMap, beforeMap, branchMap, afterMap)
     THEN {"dropped_one_sided"} ELSE {})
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
    /\ forkMap = [b \in Branches |-> EmptyMap]
    /\ mergedFrom = [b \in Branches |-> [s \in Branches |-> -1]]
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
    /\ head["main"] + head["A"] + head["B"] < 3
    /\ peerRead' = [peerRead EXCEPT ![p] = [active |-> TRUE, branch |-> b, expected |-> head[b]]]
    /\ UNCHANGED <<branchExists, parentBranch, forkFrontier, forkMap, mergedFrom, head, history, violated>>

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
              "commit", canCommit, trust, expected, h, hAfter, before, before, after, finalMap)
       /\ peerRead' = IF useCas THEN [peerRead EXCEPT ![p].active = FALSE] ELSE peerRead
       /\ UNCHANGED <<branchExists, parentBranch, forkFrontier, forkMap, mergedFrom>>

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
       /\ forkMap' = [forkMap EXCEPT ![child] = snap]
       /\ head' = [head EXCEPT ![child] = 0]
       /\ history' = [history EXCEPT ![child][0] = snap]
       /\ UNCHANGED <<mergedFrom, peerRead, violated>>

\* 4. Strict 3-way semantic merge under flock (store.py:merge_branch + merge.rs:plan_merge)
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
              /\ mergedFrom' = [mergedFrom EXCEPT ![dst][src] = srcH]
          ELSE
              UNCHANGED <<head, history, mergedFrom>>
       /\ violated' = violated \cup TransitionViolations(
              "merge", canMerge, trust, expected, dstH, hAfter, base, before, srcMap, finalMap)
       /\ peerRead' = IF useCas THEN [peerRead EXCEPT ![p].active = FALSE] ELSE peerRead
       /\ UNCHANGED <<branchExists, parentBranch, forkFrontier, forkMap>>

\* 5. Binary .loro import under flock (service.py:1308 + store.py:import_loro_bytes)
ImportLoro(b, k, incomingRec, trust) ==
    /\ branchExists[b]
    /\ incomingRec.present
    /\ LET h == head[b]
           before == history[b][h]
           after == [before EXCEPT ![k] = incomingRec]
           canImport == (trust = "author") /\ h < MaxFrontier /\ after # before
           hAfter == IF canImport THEN h + 1 ELSE h
           finalMap == IF canImport THEN after ELSE before
       IN
       /\ IF canImport THEN
              /\ head' = [head EXCEPT ![b] = h + 1]
              /\ history' = [history EXCEPT ![b][h + 1] = after]
          ELSE
              UNCHANGED <<head, history>>
       /\ violated' = violated \cup TransitionViolations(
              "import", canImport, trust, h, h, hAfter, before, before, after, finalMap)
       /\ UNCHANGED <<branchExists, parentBranch, forkFrontier, forkMap, mergedFrom, peerRead>>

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
    \/ \E b \in Branches, k \in Keys, r \in PresentRecords, t \in TrustModes:
           ImportLoro(b, k, r, t)

Spec == Init /\ [][Next]_vars

\* Bound total writes across branches for fast exhaustive TLC while preserving
\* concurrent CAS races, nested main -> A -> B merges, and incremental re-merges.
StateBound == head["main"] + head["A"] + head["B"] <= 3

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
    /\ \A b \in Branches: \A s \in Branches: mergedFrom[b][s] \in (-1)..MaxFrontier
    /\ violated \subseteq ViolationTags

NoSilentClobber ==
    "clobber" \notin violated

NoDroppedOneSidedEdits ==
    "dropped_one_sided" \notin violated

TrustBoundaryPreserved ==
    "trust_breach" \notin violated

MonotonicFrontier ==
    "frontier_regress" \notin violated

MergedFromTrackingValid ==
    \A dst \in Branches: \A src \in Branches:
        mergedFrom[dst][src] >= 0 =>
            /\ branchExists[dst]
            /\ branchExists[src]
            /\ mergedFrom[dst][src] <= head[src]

=============================================================================
