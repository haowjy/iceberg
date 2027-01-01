# The Unlocked Study

<!-- ikb
:: c:bram [Char committed] {"name":"Bram"}
:: c:clara [Char committed] {"name":"Clara"}
:: p:study [Place committed] {"name":"Surveyor's Study"}
:: part:ch9 [Part committed] {"from_page":110,"level":"chapter","summary":"The missing map"}
:: e:theft [Event committed] {"actors":["c:bram"],"location_id":"p:study","summary":"Bram walks straight into the surveyor's study and takes the map","t_page":112,"t_story":40}
:: f:forgets_latch [Fact committed] {"text":"The surveyor had a habit of leaving the window latch unhooked on Tuesdays","visibility":"common"}
f:forgets_latch -rationalizes-> e:theft ^excuse_latch [committed] {"valid_from_page":112}
:: e:housekeeper_chat [Event committed] {"actors":["c:clara"],"location_id":"p:study","summary":"Clara mentions the surveyor's forgetfulness to explain the open window","t_page":113,"t_story":41}
e:housekeeper_chat -rationalizes-> e:theft ^excuse_chat [committed] {"valid_from_page":113}
-->
Bram pushed the study sash up with one palm and lifted the rolled map off the drafting table without tripping a bell or waking the yard.

The next morning Clara shook her head at the open frame. "He never hooks the latch on Tuesdays," she remarked, though nobody had asked her about Tuesdays before.

---

**Question:** `ikb slice problems part:ch9`, `ikb slice without e:theft`, and `ikb pov c:clara --page 115`.
**Expected:** Both `rationalizes` edges (`^excuse_latch` and `^excuse_chat`) point to `e:theft` as their shared cause (`totals.workarounds == 2`, `totals.shared_causes == 1`). Dropping `e:theft` (`slice without e:theft`) makes both excuses fall with `"only rationalizes a removed record"`. Neither `rationalizes` edge leaks into `c:clara`'s POV.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "problems", "part:ch9", "--json"],
      "assertions": [
        {"path": "totals.open_problems", "eq": 0},
        {"path": "totals.workarounds", "eq": 2},
        {"path": "totals.shared_causes", "eq": 1},
        {"path": "notes.e:theft.explains", "contains": "^excuse_latch"},
        {"path": "notes.e:theft.explains", "contains": "^excuse_chat"},
        {"path": "notes.e:theft.without.falls", "eq": 2},
        {"path": "notes.^excuse_latch.kind", "eq": "workaround"},
        {"path": "notes.^excuse_latch.excuse", "eq": "f:forgets_latch"},
        {"path": "notes.^excuse_latch.for", "eq": "e:theft"}
      ]
    },
    {
      "args": ["slice", "without", "e:theft", "--json"],
      "assertions": [
        {"path": "totals.falls", "eq": 2},
        {"path": "notes.f:forgets_latch.status", "eq": "falls"},
        {"path": "notes.f:forgets_latch.why", "eq": "only rationalizes a removed record"},
        {"path": "notes.e:housekeeper_chat.status", "eq": "falls"},
        {"path": "notes.e:housekeeper_chat.why", "eq": "only rationalizes a removed record"}
      ]
    },
    {
      "args": ["pov", "c:clara", "--page", "115", "--json"],
      "assertions": [
        {"raw_not_contains": "rationalizes"},
        {"raw_not_contains": "^excuse_latch"},
        {"raw_not_contains": "^excuse_chat"}
      ]
    }
  ]
}
-->
