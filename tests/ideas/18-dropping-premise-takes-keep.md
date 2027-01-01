# The Bell in the Well

<!-- ikb
:: c:tessa [Char committed] {"name":"Tessa"}
:: c:lin [Char committed] {"name":"Lin"}
:: p:well [Place committed] {"name":"Dry Well"}
:: part:act2 [Part committed] {"from_page":90,"level":"act","summary":"The winter siege"}
:: f:siege_premise [Fact committed] {"text":"The well is the town's only source of clean water"}
part:act2 -depends_on-> f:siege_premise ^act2_on [committed] {}
:: f:second_reason [Fact committed] {"text":"Lin promised her brother to guard the cistern stairs","visibility":"common"}
:: e:descent [Event committed] {"actors":["c:tessa","c:lin"],"keep":true,"location_id":"p:well","summary":"Tessa lowers Lin into the dry well by candlelight","t_page":96,"t_story":50}
e:descent -depends_on-> f:siege_premise ^descent_on [committed] {}
:: e:vigil [Event committed] {"actors":["c:lin"],"location_id":"p:well","summary":"Lin holds the cistern stair through the night","t_page":102,"t_story":52}
e:vigil -depends_on-> f:siege_premise ^vigil_on_premise [committed] {}
e:vigil -depends_on-> f:second_reason ^vigil_on_oath [committed] {}
:: t:bell [Thread committed] {"commitment":"promised","setup_event_id":"e:descent","summary":"Whose brass bell is tangled in the well rope?"}
:: e:chime [Event committed] {"actors":["c:tessa"],"location_id":"p:well","summary":"Tessa hears the matching bell ring in the council hall","t_page":120,"t_story":60}
e:chime -payoff_for-> e:descent ^bell_payoff [committed] {}
reader_knows(f:siege_premise, 91, reliable) ^r_siege [committed] {}
-->
With the spring frozen dry, Tessa knotted the lantern rope around Lin's waist and lowered her into the shaft. Halfway down, Lin's boot struck a small brass bell wedged between the stones.

That night Lin sat alone on the cistern stairs, keeping the promise she had made her brother even after the bucket came up dry. Twenty pages later, the twin of that brass bell rang from the council table.

---

**Question:** `ikb slice without f:siege_premise` (and verify `ikb pov c:tessa --page 100` never exposes `keep`).
**Expected:** Dropping `f:siege_premise` makes `part:act2` and the author-kept scene `e:descent` **fall** (`totals.falls == 2`, `totals.keeps == 1`, `notes.f:siege_premise.keeps` contains `e:descent`), **shakes** `e:vigil` (`remaining: ["f:second_reason"]`), and leaves **hanging** the question `t:bell`, the payoff `e:chime`, and the reveal `^r_siege` (`totals.left_hanging == 3`). `c:tessa`'s POV never contains `"keep"`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "without", "f:siege_premise", "--json"],
      "assertions": [
        {"path": "totals.falls", "eq": 2},
        {"path": "totals.shaken", "eq": 1},
        {"path": "totals.left_hanging", "eq": 3},
        {"path": "totals.keeps", "eq": 1},
        {"path": "notes.f:siege_premise.keeps", "contains": "e:descent"},
        {"path": "notes.e:descent.status", "eq": "falls"},
        {"path": "notes.e:descent.keep", "eq": true},
        {"path": "notes.e:vigil.status", "eq": "shaken"},
        {"path": "notes.e:vigil.remaining", "contains": "f:second_reason"},
        {"path": "notes.t:bell.status", "eq": "left_hanging"},
        {"path": "notes.e:chime.status", "eq": "left_hanging"},
        {"path": "notes.^r_siege.status", "eq": "left_hanging"}
      ]
    },
    {
      "args": ["pov", "c:tessa", "--page", "100", "--json"],
      "assertions": [
        {"path": "snapshot.nodes.e:descent.keep", "eq": false},
        {"raw_not_contains": "\"keep\": true"},
        {"raw_not_contains": "\"keep\":true"}
      ]
    }
  ]
}
-->
