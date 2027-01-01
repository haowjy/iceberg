# The Quarantined Pier

<!-- ikb
:: c:nora [Char committed] {"name":"Nora"}
:: c:ward [Char committed] {"name":"Harbor Warden"}
:: p:pier [Place committed] {"name":"Salt Pier"}
:: part:book [Part committed] {"from_page":1,"level":"book","summary":"The Salt Ledger"}
:: part:arc_pier [Part committed] {"from_page":40,"level":"arc","parent_id":"part:book","summary":"The quarantine at Salt Pier"}
:: part:ch4 [Part committed] {"from_page":40,"level":"chapter","parent_id":"part:arc_pier","summary":"The closed manifest"}
:: part:ch5 [Part committed] {"from_page":55,"level":"chapter","parent_id":"part:arc_pier","summary":"The midnight barge"}
:: f:book_premise [Fact committed] {"text":"The port runs on written receipts rather than sworn oaths","visibility":"common"}
:: f:arc_premise [Fact committed] {"text":"Only the Harbor Warden holds the key to the quarantine ledger"}
part:book -depends_on-> f:book_premise ^book_on [committed] {}
part:arc_pier -depends_on-> f:arc_premise ^arc_on [committed] {}
-->
By page forty the town's ledgers had already passed through three hands, though none of those earlier chapters are recorded here. At Salt Pier, the iron gate stayed chained because only the Harbor Warden was supposed to hold the quarantine ledger's key.

<!-- ikb
:: e:stall [Event committed] {"actors":["c:nora","c:ward"],"location_id":"p:pier","summary":"Nora waits three days for the Warden to unlock the manifest","t_page":44,"t_story":14}
e:stall -depends_on-> f:arc_premise ^stall_on [committed] {}
:: prob:passive [Problem committed] {"on":["e:stall"],"text":"Nora stands around waiting for permission instead of acting","tried":["gave her an argument with the clerk","cut two pages of waiting"]}
-->
Nora stood by the customs shed for three mornings in a row, asking when the Warden would return with the key. Each afternoon the clerk shrugged and closed the shutter.

<!-- ikb
:: e:barge [Event committed] {"actors":["c:nora"],"location_id":"p:pier","summary":"Nora guesses the barge manifest without ever seeing the ledger","t_page":58,"t_story":18}
e:barge -depends_on-> f:arc_premise ^barge_on [committed] {}
:: prob:lucky_guess [Problem committed] {"on":["e:barge"],"text":"Nora figures out the smuggled cargo by pure luck"}
-->
When the midnight barge slipped past the breakwater, Nora named the wrong crate from memory alone and somehow landed on the crate of smuggled tin.

---

**Question:** `ikb slice problems part:arc_pier` (and verify `ikb pov c:nora --page 60` leaks neither `Problem`).
**Expected:** Both `prob:passive` (Chapter 4, flagged `repeated_fixes: true` for two `tried`) and `prob:lucky_guess` (Chapter 5) meet at `f:arc_premise`, whose `lowest_part` is `part:arc_pier` where `e:stall` and `e:barge` fall, three assertions fall with them, and `part:arc_pier` needs a new premise. The enclosing book premise `f:book_premise` is listed with `no_problem_leads_to: true`, and `c:nora`'s POV shows no `Problem`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "problems", "part:arc_pier", "--json"],
      "assertions": [
        {"path": "totals.open_problems", "eq": 2},
        {"path": "totals.shared_causes", "eq": 1},
        {"path": "totals.repeated_fixes", "eq": 1},
        {"path": "totals.premises", "eq": 2},
        {"path": "totals.untouched_premises", "eq": 1},
        {"path": "notes.f:arc_premise.explains", "contains": "prob:passive"},
        {"path": "notes.f:arc_premise.explains", "contains": "prob:lucky_guess"},
        {"path": "notes.f:arc_premise.lowest_part", "eq": "part:arc_pier"},
        {"path": "notes.f:arc_premise.premise_of", "contains": "part:arc_pier"},
        {"path": "notes.f:arc_premise.without.falls", "eq": 2},
        {"path": "notes.f:arc_premise.without.left_hanging", "eq": 1},
        {"path": "notes.f:arc_premise.without.assertions", "eq": 3},
        {"path": "notes.f:book_premise.premise_of", "contains": "part:book"},
        {"path": "notes.f:book_premise.no_problem_leads_to", "eq": true},
        {"path": "notes.prob:passive.repeated_fixes", "eq": true},
        {"path": "notes.prob:passive.part", "eq": "part:ch4"},
        {"path": "notes.prob:lucky_guess.part", "eq": "part:ch5"},
        {"path": "order.1", "eq": "f:arc_premise"}
      ]
    },
    {
      "args": ["pov", "c:nora", "--page", "60", "--json"],
      "assertions": [
        {"raw_not_contains": "prob:passive"},
        {"raw_not_contains": "prob:lucky_guess"},
        {"raw_not_contains": "pure luck"}
      ]
    }
  ]
}
-->
