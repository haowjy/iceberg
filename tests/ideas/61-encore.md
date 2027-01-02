# Encore

<!-- ikb
:: loft [Place] {"name":"Loft"}
:: bar [Place] {"name":"Bar"}
bar -sound_bleeds_to-> loft ^music
loft -connected_to-> bar ^door {"props":{"door":"locked"}}
:: pin [Object] {"name":"Pin"}
:: open [Event] {"summary":"The drawer opens","t_page":3,"mentions":["pin"]}
:: tune [Fact] {"text":"The tune is a march"}
:: sing [Event] {"summary":"May sings","t_page":4}
sing -caused_by-> open ^why
sing -needs-> tune ^what
reader_knows(tune, 1, reliable) ^first
:: guess [Expectation] {"target":"tune","because_of":["open"],"text":"A waltz","outcome":"overturned"}
-->
Upstairs, someone stamped in time.

<!-- expect
{"checks":[
  {"args":["slice","without","open","--json"],"assertions":[{"path":"notes.sing.status","eq":"falls"}]},
  {"args":["slice","without","pin","--json"],"assertions":[{"path":"notes.open.status","eq":"left_hanging"},{"path":"notes.sing","absent":true}]},
  {"args":["slice","trace_forward","pin","--json"],"assertions":[{"path":"order","contains":"open"}]},
  {"args":["slice","sightlines","loft","--json"],"assertions":[{"path":"order","contains":"^music"},{"path":"order","contains":"^door"}]},
  {"args":["slice","expectations","--json"],"assertions":[{"path":"notes.guess.already_revealed_at","eq":1}]}
]}
-->
