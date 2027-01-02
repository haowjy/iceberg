# The lantern years

<!-- ikb
:: clock [Constraint] {"name":"The calendar","statement":"One step of story time is a month","visibility":"common","year":12}
:: ada [Char] {"name":"Ada"}
:: finn [Char] {"name":"Finn"}
:: one [Part] {"summary":"The fair","level":"chapter","from_page":1}
:: fair [Event] {"summary":"Ada and Finn light a lantern at the fair","actors":["ada","finn"],"t_page":1,"t_story":160,"ages":{"ada":13,"finn":11}}
:: two [Part] {"summary":"The quay","level":"chapter","from_page":2}
:: quay [Event] {"summary":"Ada sails","actors":["ada","finn"],"t_page":2,"t_story":196,"ages":{"ada":16}}
:: three [Part] {"summary":"The return","level":"chapter","from_page":3}
:: back [Event] {"summary":"Ada comes home","actors":["ada"],"t_page":3,"t_story":256,"ages":{"ada":21}}
:: after [Event] {"summary":"The lantern burns out","t_page":4,"t_story":1456}
-->
Ada was thirteen the year they hung the lantern.

<!-- expect
{"checks":[
  {"args":["slice","shape","--json"],"assertions":[{"raw_contains":"\"finn\": \"14\""},{"raw_contains":"\"ada\": \"21\""}]},
  {"args":["pov","finn","--story","200","--json"],"assertions":[{"raw_contains":"\"age\": \"14 or 15\""},{"raw_contains":"You are 14 or 15 years old."},{"raw_not_contains":"\"ada\": 13"}]},
  {"args":["pov","finn","--page","2","--json"],"assertions":[{"raw_not_contains":"years old"}]},
  {"args":["pov","ada","--story","200","--page","2","--format","md","--json"],"assertions":[{"raw_contains":"You are 16 or 17 years old."}]},
  {"args":["slice","reader_knows","--mode","reader","--page","3","--json"],"assertions":[{"raw_not_contains":"\"ada\": 13"}]}
]}
-->
