# The whistle

<!-- ikb
:: jo [Char committed] {"name":"Jo"}
:: boy [Thread] {"summary":"Who whistles at night?","commitment":"promised","setup_event_id":"call","payoff_event_id":"nest"}
:: call [Event] {"summary":"A whistle outside","actors":["jo"],"t_page":1}
:: nest [Event] {"summary":"Jo finds a starling","actors":["jo"],"t_page":9}
call -foreshadows-> nest ^note
-->
Jo whistled. Something in the gutter answered.

<!-- expect
{"checks":[
  {"args":["slice","open_setups","--page","1","--json"],"assertions":[{"path":"order","contains":"boy"}]},
  {"args":["slice","open_setups","--page","9","--json"],"assertions":[{"path":"order","eq":[]}]},
  {"args":["find","starling","--json"],"assertions":[{"path":"records.0.canon_status","eq":"tentative"}]},
  {"args":["find","starling","--canon-only","--json"],"assertions":[{"path":"records","eq":[]}]},
  {"args":["pov","jo","--page","9","--json"],"assertions":[{"path":"snapshot.nodes.nest.canon_status","eq":"tentative"}]},
  {"args":["pov","jo","--page","9","--canon-only","--json"],"assertions":[{"raw_not_contains":"starling"}]}
]}
-->
