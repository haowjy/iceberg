# Morning deliveries

<!-- ikb
:: lag [Fact committed] {"text":"Door lag is the interval between the first knock and the door opening"}
:: abstract [Part committed] {"summary":"Abstract","from_page":1}
abstract -needs-> lag ^early [committed] {}
-->
Door lag increased on days when the driver wore gloves.

<!-- ikb
:: methods [Part committed] {"summary":"Methods","from_page":2}
reader_knows(lag, 2, reliable) ^definition [committed] {}
-->
We timed each delivery from the first knock until the door opened. We call this interval door lag.

<!-- ikb
:: findings [Part committed] {"summary":"Discussion","from_page":3}
findings -needs-> lag ^late [committed] {}
-->
Several residents said they missed the first knock. Quieter knocks may account for the longer door lag.

---

Where have we used a term before defining it? Run `ikb slice needs lag`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice","needs","lag","--json"],
      "assertions": [
        {"path":"notes.^early.page","eq":1},
        {"path":"notes.^early.explained","eq":2},
        {"path":"notes.^early.told_by_then","eq":false},
        {"path":"notes.^late.told_by_then","eq":true}
      ]
    }
  ]
}
-->
