------------------------ MODULE LoroKBStoreBuggy ------------------------
(*
  Intentional-bug mutation of LoroKBStore to prove TLC catches broken invariants.
  Mutation: omits the expected_frontier CAS check in Commit, allowing a stale peer
  to silently clobber a concurrent peer's commit.
*)
EXTENDS LoroKBStore

BuggyCommit(p, b, k, newRec, trust, useCas) ==
    /\ branchExists[b]
    /\ (~useCas \/ (peerRead[p].active /\ peerRead[p].branch = b))
    /\ LET h == head[b]
           expected == IF useCas THEN peerRead[p].expected ELSE h
           before == history[b][h]
           after == [before EXCEPT ![k] = newRec]
           \* INTENTIONAL BUG: omits `expected = h` CAS check!
           trustOk == MapTrustOk(before, after, trust)
           canCommit == trustOk /\ h < MaxFrontier /\ after # before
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

BuggyNext ==
    \/ \E p \in Peers, b \in Branches: PeerReadHead(p, b)
    \/ \E p \in Peers, b \in Branches, k \in Keys, r \in MaybeRecord, t \in TrustModes, cas \in BOOLEAN:
           BuggyCommit(p, b, k, r, t, cas)
    \/ \E child \in {"A", "B"}, parent \in {"main", "A"}:
           CreateBranch(child, parent)
    \/ \E p \in Peers, src \in {"A", "B"}, dst \in {"main", "A"}, t \in TrustModes, cas \in BOOLEAN:
           MergeBranch(p, src, dst, t, cas)
    \/ \E p \in Peers, b \in Branches, k \in Keys, r \in PresentRecords, t \in TrustModes, cas \in BOOLEAN:
           ImportLoro(p, b, k, r, t, cas)

BuggySpec == Init /\ [][BuggyNext]_vars

=============================================================================
