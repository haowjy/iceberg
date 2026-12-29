------------------------- MODULE LoroKBStoreNested -------------------------
(*
  The same protocol with one key, one author and two record values, so that TLC can go deep enough for
  a nested branch to be merged into both its parent and main, more than once, with reverted edits.
  Records are never deleted here, as in the store.
*)
EXTENDS LoroKBStore

AuthorOnly == {"author"}
TwoRecords == {RecAgent, RecAuthor}

=============================================================================
