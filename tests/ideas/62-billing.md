# Top billing

<!-- ikb
:: may [Char] {"name":"May","motive":"Spite"}
:: jo [Char] {"name":"Jo"}
:: need [Want] {"owner":"may","text":"Forgiveness","visibility":"secret"}
:: solo [Want] {"owner":"may","text":"A solo","from":"need"}
:: play [Event] {"summary":"Jo plays the opening bars","actors":["may","jo"],"t_page":3}
play -hinders-> solo ^snag {"valid_from_page":3,"props":{"public":true}}
:: tune [Fact] {"text":"My favourite tune"}
says(jo, tune, asserts) ^line {"event_id":"play","words":"That song again."}
believes(may, tune, knows_true, told_by, ^line) ^heard
believes(jo, solo, knows_true, inferred, play) ^guess
:: kit [Char] {"name":"Kit"}
:: wings [Event] {"summary":"May talks to Kit in the wings","actors":["may","kit"],"t_page":3}
says(may, solo, denies) ^shrug {"event_id":"wings","words":"Me? I like the chorus."}
says(may, solo, hides) ^gulp {"event_id":"wings"}
-->
May took the microphone off its stand.

<!-- expect
{"checks":[
  {"args":["pov","may","--page","2","--json"],"assertions":[{"raw_contains":"A solo"},{"raw_not_contains":"Forgiveness"},{"raw_not_contains":"Spite"},{"raw_not_contains":"need"}]},
  {"args":["pov","jo","--page","2","--json"],"assertions":[{"raw_not_contains":"A solo"}]},
  {"args":["pov","jo","--page","3","--json"],"assertions":[{"raw_contains":"A solo"},{"raw_not_contains":"^snag"}]},
  {"args":["pov","kit","--page","3","--json"],"assertions":[{"raw_contains":"I like the chorus"},{"raw_not_contains":"solo"},{"raw_not_contains":"denies"},{"raw_not_contains":"^gulp"}]},
  {"args":["pov","may","--page","3","--format","md","--json"],"assertions":[{"raw_contains":"Jo: “That song again.”"},{"raw_not_contains":"Jo asserts"},{"raw_not_contains":"^snag"}]}
]}
-->
