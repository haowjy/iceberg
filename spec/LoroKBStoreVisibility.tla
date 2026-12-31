---------------------- MODULE LoroKBStoreVisibility ----------------------
(*
  LoroKBStore with one peer and one key whose record is either guarded or open, so TLC can try
  every way for an agent to open a guarded Fact or Thread: a commit, a merge or an import.
*)
EXTENDS LoroKBStore

GuardedOrOpen == {RecAgent, RecGuarded}

=============================================================================
