# The latch

<!-- ikb
:: first [Part committed] {"summary":"Arrival","from_page":1}
:: knock [Event committed] {"summary":"Three knocks","t_page":1}
:: turn [Event committed] {"summary":"Key turns inside","t_page":2}
-->
Three knocks. I waited while someone inside turned the key.

<!-- ikb
:: last [Part committed] {"summary":"Departure","from_page":90}
:: return [Event committed] {"summary":"I turn the key outside","t_page":90}
:: reply [Event committed] {"summary":"Three knocks","t_page":91}
:: par:ring [Parallel committed] {"sides":["first","last"]}
:: par:key [Parallel committed] {"in":"par:ring","sides":{"first":"turn","last":"return"},"match":"changed","ground":"The key is outside now"}
:: par:three [Parallel committed] {"in":"par:ring","sides":{"first":"knock","last":"reply"},"match":"same"}
-->
I turned the key from the landing. Halfway down the stairs I heard three knocks.

---

How does the last scene reverse the first?

<!-- expect
{"checks":[
  {"args":["slice","parallels","return","--json"],"assertions":[
    {"path":"notes.par:ring.page_order.first","eq":["par:three","par:key"]},
    {"path":"notes.par:ring.page_order.last","eq":["par:key","par:three"]},
    {"path":"notes.par:ring.order_matches","eq":false},
    {"raw_contains":"The key is outside now"}]}
]}
-->
