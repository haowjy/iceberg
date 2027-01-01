# The Courier's Shortcut

<!-- ikb
:: c:orin [Char committed] {"name":"Orin"}
:: c:hale [Char committed] {"name":"Hale"}
:: p:pass [Place committed] {"name":"Cinder Pass"}
:: f:old_premise [Fact committed] {"text":"Orin rides through Cinder Pass because the coast road is flooded"}
:: f:new_premise [Fact committed] {"supersedes":"f:old_premise","text":"Orin rides through Cinder Pass to beat Hale to the relay tower"}
:: e:shortcut [Event committed] {"actors":["c:orin"],"location_id":"p:pass","summary":"Orin takes the high ridge trail alone at dusk","t_page":142,"t_story":70}
e:shortcut -depends_on-> f:new_premise ^shortcut_on [committed] {}
:: e:arrival [Event committed] {"actors":["c:orin","c:hale"],"location_id":"p:pass","summary":"Orin reaches the relay tower first and finds Hale's horse already saddled","t_page":148,"t_story":72}
e:arrival -caused_by-> e:shortcut ^arrival_from [committed] {}
:: prob:weather [Problem committed] {"because_of":["f:old_premise"],"on":["e:shortcut"],"status":"fixed","text":"The sudden flood contradicted the dry harvest two chapters earlier","tried":["pushed the storm back a day","made it a broken dike"]}
:: prob:pacing [Problem committed] {"on":["e:arrival"],"text":"If Orin is racing Hale, Hale has no reason to linger at the tower"}
-->
Nothing before page one hundred forty is recorded in this draft, and no chapter Parts have been outlined yet. After dropping the flood premise, Orin took the high ridge trail to beat Hale to the relay tower instead — solving the weather snag, only to leave Hale standing idle at the tower waiting for him.

---

**Question:** `ikb slice problems` (with no Part target, in the middle of an unoutlined book).
**Expected:** The `fixed` problem `prob:weather` (whose `because_of` points at the superseded `f:old_premise`) passes `ikb check` cleanly and is omitted from `slice problems`. The moved open problem `prob:pacing` traces back through `e:arrival` -> `e:shortcut` -> `f:new_premise`, reporting `totals.open_problems == 1` and keeping the nearer `e:arrival` as the single-problem cause (with `e:shortcut` and `f:new_premise` deduplicated since they explain the same single problem).

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "problems", "--json"],
      "assertions": [
        {"path": "totals.open_problems", "eq": 1},
        {"path": "totals.causes", "eq": 1},
        {"path": "order", "eq": ["prob:pacing", "e:arrival"]},
        {"path": "notes.e:arrival.explains", "contains": "prob:pacing"},
        {"path": "notes.prob:weather", "absent": true},
        {"raw_not_contains": "prob:weather"}
      ]
    },
    {
      "args": ["slice", "without", "f:new_premise", "--json"],
      "assertions": [
        {"path": "totals.falls", "eq": 2},
        {"path": "notes.e:shortcut.status", "eq": "falls"},
        {"path": "notes.e:arrival.status", "eq": "falls"}
      ]
    }
  ]
}
-->
