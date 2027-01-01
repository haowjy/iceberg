# The Missing Ledger

<!-- ikb
:: c:alden [Char committed] {"name":"Alden"}
:: v:nar [Voice committed] {"name":"Omniscient narrator","person":"third","tense":"past"}
:: f:forged [Fact committed] {"text":"Alden forged the harbour ledger","visibility":"secret"}
:: e:breakfast [Event committed] {"actors":["c:alden"],"summary":"Alden takes breakfast calmly","t_page":1,"t_story":1}
-->
Alden buttered his toast with steady fingers and asked the maid whether the morning post had arrived.

<!-- ikb
says(v:nar, f:forged, hides) ^skip_ledger [committed] {"t_page":2,"words":"The narrator passes over the forged ledger in the drawer."}
-->
Of the second ledger locked beneath his floorboards, nothing was said that morning, nor for three chapters after.

---

**Question:** `ikb slice voice v:nar` (and verify `ikb find forged --mode reader --page 2` hides it).
**Expected:** `^skip_ledger` is reported as `hidden_though_known`, resting on `v:nar` and `f:forged`; the reader view at page 2 does not reveal `^skip_ledger` or `f:forged`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "voice", "v:nar", "--json"],
      "assertions": [
        {"path": "totals.hidden_though_known", "eq": 1},
        {"path": "notes.^skip_ledger.verdict", "eq": "hidden_though_known"},
        {"path": "notes.^skip_ledger.rests_on", "contains": "v:nar"},
        {"path": "notes.^skip_ledger.rests_on", "contains": "f:forged"}
      ]
    },
    {
      "args": ["find", "forged", "--mode", "reader", "--page", "2", "--json"],
      "assertions": [
        {"path": "nodes", "eq": []},
        {"raw_not_contains": "skip_ledger"}
      ]
    }
  ]
}
-->
