# At the mill

<!-- ikb
:: mill [Place committed] {"name":"Six Mile Mill"}
:: kit [Char committed] {"name":"Kit"}
:: lark [Object committed] {"name":"Lark"}
:: launch [Event committed] {"summary":"Kit floats Lark out of the mill","location_id":"mill","actors":["kit"],"mentions":["lark"],"t_page":1}
:: par:three [Parallel committed] {"sides":["mill","kit","lark"],"through":["launch"]}
-->
When the water reached the hooks where Kit hung the meal sacks he floated *Lark* out through the loading doors. The mill went on grinding behind him.

<!-- ikb
:: stop [Event committed] {"summary":"The wheel jams","t_page":2}
-->
Something went between the paddles. In the sudden quiet Kit heard the ducks again.

<!-- ikb
:: rest [Event committed] {"summary":"Kit sleeps","t_page":3}
-->
He shipped the oars, made a pillow of his boots and slept.

<!-- ikb
:: beach [Event committed] {"summary":"Lark runs aground","t_page":4}
:: par:still [Parallel committed] {"in":"par:three","sides":{"mill":"stop","kit":"rest","lark":"beach"},"match":"same","ground":"Each comes to rest"}
-->
In the morning he stood up in the boat to see how far he'd come. A cow was licking the paint off the bow.

---

What brings all three together? If I lose the nap, which two stops does it answer?

<!-- expect
{"checks":[
  {"args":["slice","parallels","kit","--json"],"assertions":[
    {"path":"order","contains":"launch"},
    {"path":"order","contains":"par:still"},
    {"path":"notes.par:three.page_order.lark","eq":["par:still"]},
    {"path":"notes.par:three.unmatched","eq":[]},
    {"path":"notes.par:still.spoken","eq":[]},
    {"raw_contains":"through"}]},
  {"args":["slice","without","rest","--json"],"assertions":[
    {"path":"notes.rest.counterparts","eq":["beach","stop"]},
    {"path":"totals.falls","eq":0}]}
]}
-->
