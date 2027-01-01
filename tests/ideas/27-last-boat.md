# The last boat

<!-- ikb
:: jo [Char committed] {"name":"Detective Jo Fry"}
:: el [Char committed] {"name":"Detective El Cox"}
:: noon [Fact committed] {"text":"The porter saw Nell at the station as its clock struck twelve."}
:: alibi [Fact committed] {"text":"Nell missed the noon boat.","role":"alibi"}
alibi -depends_on-> noon ^boat [committed] {"props":{"ground":"Only the noon sailing. She could have hired a skiff."}}
says(jo,^boat,asserts) ^yes [committed] {"words":"Then she missed it."}
-->
The porter put Nell under the clock at the first stroke of twelve. Fry shut her book. “Then she missed it.”

<!-- ikb
:: fast [Fact committed] {"text":"The station clock gains ten minutes a day."}
fast -counts_against-> ^boat ^doubt [committed] {}
says(el,^boat,denies) ^no [committed] {"words":"By that clock I was born tomorrow."}
:: gap [Problem committed] {"text":"Why does Fry let Nell go?","on":["alibi"]}
-->
“By that clock I was born tomorrow.” Cox tapped the dial. “Ten minutes a day it gains. Ask him when he last put it back.”

---

Both detectives trust the porter. Who accepts the step from the hour he heard to the boat Nell missed?

<!-- expect
{"checks":[
  {"args":["slice","trace_back","alibi","--json"],"assertions":[
    {"raw_contains":"fast -counts_against-> ^boat"},
    {"raw_contains":"Only the noon sailing"},
    {"raw_contains":"says(jo, ^boat, asserts)"},
    {"raw_contains":"says(el, ^boat, denies)"},
    {"path":"order","contains":"fast"}]},
  {"args":["slice","without","noon","--json"],"assertions":[
    {"path":"notes.alibi.status","eq":"falls"},
    {"path":"notes.alibi.lost.depends_on","eq":["noon"]},
    {"path":"order","contains":"^no"},
    {"path":"order","contains":"^doubt"},
    {"raw_contains":"Only the noon sailing"}]},
  {"args":["slice","without","fast","--json"],"assertions":[
    {"path":"totals.falls","eq":0},{"path":"totals.shaken","eq":0},
    {"path":"totals.assertions","eq":1}]},
  {"args":["slice","problems","--json"],"assertions":[
    {"path":"notes.alibi.explains","eq":["gap"]},
    {"path":"notes.fast","absent":true},
    {"path":"order","contains":"^yes"},
    {"path":"order","contains":"^no"},
    {"path":"order","contains":"^doubt"},
    {"raw_contains":"Only the noon sailing"}]},
  {"args":["slice","trace_forward","noon","--json"],"assertions":[
    {"path":"order","contains":"^no"},{"path":"order","contains":"^doubt"}]}
]}
-->
