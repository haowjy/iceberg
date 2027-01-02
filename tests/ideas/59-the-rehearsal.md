# The rehearsal

<!-- ikb
:: jo [Char] {"name":"Jo"}
:: kit [Char] {"name":"Kit"}
:: note [Fact] {"text":"The pianist has quit","visibility":"secret"}
:: act [Part] {"summary":"Rehearsal","level":"scene","voice":"jo","pace":"scene","distance":2}
:: bell [Part] {"summary":"The bell rings","parent_id":"act","from_page":1}
:: empty [Part] {"summary":"An hour later","parent_id":"act","level":"beat","from_page":3,"pace":"ellipsis","distance":5}
:: ring [Event] {"summary":"Jo calls Kit","actors":["jo","kit"],"t_page":1}
says(jo, note, asserts) ^call {"event_id":"ring","words":"He quit."}
believes(kit, note, knows_true, told_by, ^call) ^heard
-->
Kit pulled the piano bench into the wings.

<!-- expect
{"checks":[
  {"args":["slice","shape","act","--json"],"assertions":[
    {"path":"notes.bell.level","eq":"scene"},{"path":"notes.bell.pace","eq":"scene"},{"path":"notes.bell.distance","eq":2},
    {"path":"notes.empty.level","eq":"beat"},{"path":"notes.empty.pace","eq":"ellipsis"},{"path":"notes.empty.distance","eq":5},{"path":"notes.empty.voice","eq":"jo"}
  ]},
  {"args":["pov","kit","--page","1","--json"],"assertions":[{"raw_contains":"The pianist has quit"},{"raw_not_contains":"Rehearsal"}]}
]}
-->
