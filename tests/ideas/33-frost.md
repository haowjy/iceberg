# Six pots

<!-- ikb
:: cold [Fact committed] {"text":"The pond will freeze tonight"}
:: pots [Event committed] {"summary":"Eli takes in the geraniums","t_page":1}
:: forecast [Expectation committed] {"target":"cold","because_of":["pots"]}
-->
Eli lugged the geraniums indoors, all six pots. The boys got their skates out.

<!-- ikb
reader_knows(cold, 2, reliable) ^ice [committed] {}
-->
In the morning a sparrow walked across the pond.

---

Did the boys read the signs right? Run `ikb slice expectations cold`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice","expectations","cold","--json"],
      "assertions": [
        {"path":"notes.forecast.expects","eq":"The pond will freeze tonight"},
        {"path":"notes.forecast.outcome","eq":"confirmed"},
        {"path":"notes.forecast.page","eq":1},
        {"path":"notes.^ice.page","eq":2}
      ]
    }
  ]
}
-->
