# Before the draw

<!-- ikb
:: ask [Event committed] {"summary":"They lay out the envelopes","t_page":1,"t_story":1}
:: key [Event committed] {"summary":"Jo gets the key","t_page":2,"t_story":2}
:: heir [Thread committed] {"summary":"Who gets the key?","setup_event_id":"ask","payoff_event_id":"key"}
-->
One of the three envelopes would hold the key to the shop. Jo picked the thin one and felt the teeth through the paper.

Run `ikb slice questions`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice","questions","--json"],
      "assertions": [
        {"path":"notes.heir","eq":{"page":1,"setup":"ask","answer":"key","answered":2,"kind":"suspense"}}
      ]
    }
  ]
}
-->
