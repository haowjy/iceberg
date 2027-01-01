# Full fare

<!-- ikb
:: man [Char committed] {"name":"The ferryman"}
:: father [Fact committed] {"text":"The ferryman is Nell’s father","visibility":"secret"}
delivery(man, initial_fact) ^birth [committed] {"fact_id":"father","summary":"He was there at the birth"}
believes(man, father, knows_true) ^knew [committed] {"acquisition":"initial","delivery_id":"^birth","valid_from_story":1}
:: fare [Event committed] {"summary":"The ferryman charges Nell full fare","t_page":2}
:: guess [Expectation committed] {"target":"father","text":"He has never met Nell","outcome":"overturned","because_of":["fare"]}
-->
“Even for a child?” Nell asked. He held out his hand for the other penny.

<!-- ikb
:: nick [Fact committed] {"text":"A notch in his ear like Nell’s"}
reader_knows(nick, 3, reliable) ^ear [committed] {"exposure":"buried"}
nick -foreshadows-> father ^notch [committed] {}
-->
He turned to spit. Nell put a finger to the little nick in her own ear.

<!-- ikb
:: tune [Fact committed] {"text":"He knows the family tune"}
reader_knows(tune, 5, reliable) ^song [committed] {"exposure":"buried"}
tune -foreshadows-> father ^hum [committed] {}
-->
He whistled while he worked the chain. She came in on the third bar, where her mother always did.

<!-- ikb
reader_knows(father, 7, reliable) ^turn [committed] {}
-->
“Your mother said to take the money,” he said at the landing. “She was afraid you'd stay with me if you knew I was your dad.”

---

What has Nell's father let slip before the landing? Run `ikb slice expectations father`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice","expectations","father","--json"],
      "assertions": [
        {"path":"order","eq":["father","guess","^notch","^hum","^turn","^knew","fare","nick","tune"]},
        {"path":"notes.guess.page","eq":2},
        {"path":"notes.guess.because_of","eq":["fare"]},
        {"path":"notes.guess.expects","eq":"He has never met Nell"},
        {"path":"notes.guess.outcome","eq":"overturned"},
        {"path":"notes.^notch.page","eq":3},
        {"path":"notes.^notch.exposure","eq":"buried"},
        {"path":"notes.^hum.page","eq":5},
        {"path":"notes.^hum.exposure","eq":"buried"},
        {"path":"notes.^turn.page","eq":7},
        {"path":"notes.^knew.knows","eq":"man"}
      ]
    },
    {
      "args": ["slice","without","fare","--json"],
      "assertions": [
        {"path":"notes.guess.status","eq":"falls"}
      ]
    },
    {
      "args": ["slice","without","father","--json"],
      "assertions": [
        {"path":"notes.guess.status","eq":"falls"}
      ]
    },
    {
      "args": ["slice","reader_knows","--mode","reader","--page","5","--json"],
      "assertions": [
        {"raw_not_contains":"father"}
      ]
    }
  ]
}
-->
