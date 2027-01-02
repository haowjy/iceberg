# The rates

<!-- ikb
:: mae [Char committed] {"name":"Mae"}
:: jo [Char committed] {"name":"Jo"}
:: dad [Char committed] {"name":"Dad"}
:: stay [Want committed] {"owner":"mae","text":"Keep the farm","valid_from_page":1}
:: keep [Want committed] {"owner":"jo","text":"Keep the farm","valid_from_page":3}
:: par:sisters [Parallel committed] {"sides":["mae","jo"],"measure":"dad"}
:: par:aim [Parallel committed] {"in":"par:sisters","sides":{"mae":"stay","jo":"keep"},"match":"same","ground":"Keep the farm"}
-->
Dad had paid the rates in eggs one year. Come June the council would sell the farm if his daughters couldn't find eighty pounds.

<!-- ikb
:: hide [Event committed] {"summary":"Mae hides the bill","t_page":2}
-->
Mae steamed the envelope open over the kettle. She put the bill under the lino where the table rocked and sent the empty envelope back, marked *Gone away*.

<!-- ikb
:: post [Event committed] {"summary":"Jo prints the bill","t_page":4}
:: par:means [Parallel committed] {"in":"par:sisters","sides":{"mae":"hide","jo":"post"},"match":"opposite","ground":"Who gets to see the bill","unspoken":true}
-->
Her sister Jo had a friend at the *Gazette*. She gave him the duplicate and a photograph of the henhouse. By Friday the postman had to bring the van.

<!-- ikb
says(dad, par:means, asserts) ^line [committed] {"words":"One of you puts it under the floor and the other puts it on the front page.","t_page":5}
-->
“One of you puts it under the floor and the other puts it on the front page.” Dad took his knife to the first letter. A postal order for ten bob fell into his lap.

---

What do the sisters agree on? Did Dad say the part I wanted left to the reader?

<!-- expect
{"checks":[
  {"args":["slice","parallels","mae","--json"],"assertions":[
    {"path":"notes.par:sisters.order_matches","eq":true},
    {"path":"notes.par:sisters.page_order.jo","eq":["par:aim","par:means"]},
    {"path":"notes.par:aim.spoken","eq":[]},
    {"path":"notes.par:means.spoken","eq":["^line"]},
    {"path":"notes.par:means.said_anyway","eq":true},
    {"path":"order","contains":"dad"},
    {"raw_contains":"opposite"}]},
  {"args":["slice","without","post","--json"],"assertions":[
    {"path":"notes.post.counterparts","eq":["hide"]},
    {"path":"order","contains":"hide"},
    {"path":"notes.hide.status","absent":true}]}
]}
-->
