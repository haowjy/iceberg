# First frost

<!-- ikb
:: a [Fact committed] {"text":"Ice at the north pool."}
:: b [Fact committed] {"text":"Ice at the south pool."}
:: c [Fact committed] {"text":"Ice in the quarry."}
-->
At dawn the dipper broke a skin of ice at the north and south pools. At the quarry we had to use the handle.

<!-- ikb
:: all [Fact committed] {"text":"All three pools froze."}
:: some [Fact committed] {"text":"At least one pool froze."}
all -depends_on-> a ^survey [committed] {"props":{"and":["b","c"]}}
some -depends_on-> a ^north [committed] {}
some -depends_on-> b ^south [committed] {}
some -depends_on-> c ^quarry [committed] {}
:: scope [Problem committed] {"text":"Can we keep the headline?","on":["all"]}
:: site [Problem committed] {"text":"Check quarry location.","on":["c"]}
-->
All three pools froze overnight. If the quarry proves to lie outside the survey boundary we can still report ice on the estate.

---

What survives without the quarry sample?

<!-- expect
{"checks":[
  {"args":["slice","without","c","--json"],"assertions":[
    {"path":"notes.all.status","eq":"falls"},{"path":"notes.some.status","eq":"shaken"},
    {"path":"notes.some.remaining","eq":["a","b"]}]},
  {"args":["slice","problems","--json"],"assertions":[
    {"path":"notes.c.explains","eq":["scope","site"]},
    {"path":"notes.c.without.falls","eq":1},{"path":"notes.c.without.shaken","eq":1}]},
  {"args":["slice","trace_back","all","--json"],"assertions":[
    {"path":"order","contains":"a"},{"path":"order","contains":"b"},{"path":"order","contains":"c"}]}
]}
-->
