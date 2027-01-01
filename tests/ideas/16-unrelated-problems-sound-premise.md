# The Quiet Ferry

<!-- ikb
:: c:ida [Char committed] {"name":"Ida"}
:: c:ferryman [Char committed] {"name":"Ferryman"}
:: p:crossing [Place committed] {"name":"Reed Crossing"}
:: part:ch7 [Part committed] {"from_page":80,"level":"chapter","summary":"Across the reeds"}
:: f:ferry_premise [Fact committed] {"text":"The ferry only crosses while the tide runs slack","visibility":"common"}
part:ch7 -depends_on-> f:ferry_premise ^ch7_on [committed] {}
-->
Halfway through the journey, Ida reached Reed Crossing with a half-hour left in the slack tide.

<!-- ikb
:: e:fare [Event committed] {"actors":["c:ida","c:ferryman"],"location_id":"p:crossing","summary":"Ida bargains over the silver fare","t_page":82,"t_story":30}
:: prob:voice_flat [Problem committed] {"on":["e:fare"],"text":"The ferryman sounds too polite for a river hand","tried":["shortened his lines","swapped in river slang"]}
-->
"If you would kindly place your silver on the rail, madam, we shall depart presently," the ferryman said, folding his gloves neatly.

<!-- ikb
:: e:lantern [Event committed] {"actors":["c:ida"],"location_id":"p:crossing","summary":"Ida notices the far shore lantern","t_page":86,"t_story":31}
:: prob:geography [Problem committed] {"on":["e:lantern"],"text":"The far bank feels too close for a two-mile crossing"}
-->
Across the water, Ida could almost read the painted letters on the boathouse sign, though the chart said the river ran two miles wide.

---

**Question:** `ikb slice problems part:ch7`.
**Expected:** `prob:voice_flat` and `prob:geography` share no recorded cause (`totals.shared_causes == 0`, `notes.part:ch7.problems_share_nothing == true`). The chapter's premise `f:ferry_premise` is untouched (`no_problem_leads_to: true`), and `prob:voice_flat` is flagged for having two failed `tried` fixes.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "problems", "part:ch7", "--json"],
      "assertions": [
        {"path": "totals.open_problems", "eq": 2},
        {"path": "totals.shared_causes", "eq": 0},
        {"path": "totals.repeated_fixes", "eq": 1},
        {"path": "totals.untouched_premises", "eq": 1},
        {"path": "notes.part:ch7.problems_share_nothing", "eq": true},
        {"path": "notes.prob:voice_flat.shares_nothing", "eq": true},
        {"path": "notes.prob:voice_flat.repeated_fixes", "eq": true},
        {"path": "notes.prob:geography.shares_nothing", "eq": true},
        {"path": "notes.f:ferry_premise.no_problem_leads_to", "eq": true}
      ]
    }
  ]
}
-->
