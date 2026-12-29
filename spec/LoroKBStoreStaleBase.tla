----------------------- MODULE LoroKBStoreStaleBase -----------------------
(*
  Intentional-bug mutation: the merge base the store used before `_ancestry.py`. It borrowed the
  version of the source's ancestor that the target last merged, even when the source had forked
  before that version, so what the ancestor wrote in between looked like something the source removed.
*)
EXTENDS LoroKBStore

LastMerged(dst, src) ==
    LET hs == {h \in 0..head[dst]: mergeOf[dst][h][1] = src}
    IN IF hs = {} THEN -1 ELSE mergeOf[dst][CHOOSE h \in hs: \A i \in hs: i <= h][2]

StaleMergeBaseMap(dst, src) ==
    LET dc == IF parentBranch[src] = dst THEN src ELSE parentBranch[src]
    IN IF LastMerged(dst, src) >= 0 THEN history[src][LastMerged(dst, src)]
       ELSE IF LastMerged(dst, dc) >= 0 THEN history[dc][LastMerged(dst, dc)]
       ELSE history[dc][0]

=============================================================================
