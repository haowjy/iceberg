# The ticket

<!-- ikb
:: main [Thread committed] {"summary":"Mother's trip"}
:: sub [Thread committed] {"summary":"Her son's trip"}
:: ask [Event committed] {"summary":"She asks for a single","t_page":1}
:: pay [Event committed] {"summary":"She pays","t_page":2}
:: ride [Event committed] {"summary":"She rides home","t_page":3}
-->
Mother asked for a single and counted seven pennies into the driver's hand. She sat upstairs for the view of the docks.

<!-- ikb
:: beg [Event committed] {"summary":"He asks for a single","t_page":4}
:: sit [Event committed] {"summary":"He rides home","t_page":5}
:: par:fare [Parallel committed] {"sides":["main","sub"]}
:: par:single [Parallel committed] {"in":"par:fare","sides":{"main":"ask","sub":"beg"},"match":"same"}
:: par:coins [Parallel committed] {"in":"par:fare","sides":{"main":"pay"}}
:: par:seat [Parallel committed] {"in":"par:fare","sides":{"main":"ride","sub":"sit"},"match":"changed","ground":"The boy sits below"}
-->
On the next bus her son asked for a single. The driver winked and jerked his thumb at the seat behind him.

---

Which act of Mother's has no answer on the second bus?

<!-- expect
{"checks":[
  {"args":["slice","parallels","sub","--json"],"assertions":[
    {"path":"notes.par:fare.unmatched","eq":["pay"]},
    {"path":"notes.par:coins.missing_on","eq":["sub"]},
    {"path":"notes.par:fare.order_matches","eq":true},
    {"path":"notes.par:fare.page_order.main","eq":["par:single","par:coins","par:seat"]},
    {"path":"notes.par:fare.page_order.sub","eq":["par:single","par:seat"]}]}
]}
-->
