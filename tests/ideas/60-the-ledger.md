# The ledger

<!-- ikb
:: nan [Char] {"name":"Nan"}
:: abe [Char] {"name":"Abe"}
:: short [Fact] {"text":"Abe has been skimming the till","visibility":"secret"}
believes(abe, short, knows_true, initial) ^abe_knows
:: sums [Event] {"summary":"Nan adds up the week twice","actors":["nan"],"t_page":4,"t_story":4}
believes(nan, short, knows_true, inferred, sums) ^nan_sees
-->
She did the sum again from the bottom.

<!-- expect
{"checks":[
  {"args":["pov","abe","--page","1","--json"],"assertions":[{"raw_contains":"skimming"},{"path":"snapshot.beliefs.^abe_knows.target","eq":"short"}]},
  {"args":["pov","nan","--page","3","--json"],"assertions":[{"raw_not_contains":"skimming"},{"raw_not_contains":"abe_knows"}]},
  {"args":["pov","nan","--page","4","--json"],"assertions":[{"raw_contains":"skimming"},{"raw_not_contains":"abe_knows"}]}
]}
-->
