# The pink slip

<!-- ikb
:: cal [Char committed] {"name":"Cal"}
:: shift [Fact committed] {"text":"The late shift is cancelled"}
delivery(cal, visual_action) ^notice [committed] {"fact_id":"shift","summary":"A pink slip in the pay packet"}
believes(cal, shift, knows_true) ^read [committed] {"acquisition":"observed","delivery_id":"^notice"}
says(cal, shift, asserts) ^line [committed] {"words":"They gave us all the pink slip."}
:: leave [Event committed] {"summary":"Cal walks home"}
:: meet [Event committed] {"summary":"Cal runs into his brother"}
leave -depends_on-> shift ^reason [committed] {"props":{"ground":"The pink slip"}}
meet -caused_by-> leave ^chance [committed] {}
-->
“What are you doing out in the daylight?”

<!-- expect
{"checks":[
  {"args":["slice","trace_forward","leave","--json"],"assertions":[
    {"path":"order","contains":"meet"},{"path":"order","contains":"^chance"},{"raw_not_contains":"^reason"},{"raw_not_contains":"shift"}
  ]},
  {"args":["slice","without","shift","--json"],"assertions":[
    {"path":"totals.assertions","eq":5},{"path":"order","contains":"^line"},{"path":"order","contains":"^read"},
    {"path":"order","contains":"^notice"},{"path":"order","contains":"^reason"},{"path":"order","contains":"^chance"},
    {"path":"notes.meet.status","eq":"falls"}
  ]},
  {"args":["find","pink","--json"],"assertions":[
    {"path":"records.0.id","eq":"^line"},{"path":"records.1.id","eq":"^notice"},{"path":"records.2.id","eq":"^reason"}
  ]},
  {"args":["find","pink","--kind","Delivery","--json"],"assertions":[{"path":"records.0.id","eq":"^notice"},{"path":"records.1","absent":true}]}
]}
-->
