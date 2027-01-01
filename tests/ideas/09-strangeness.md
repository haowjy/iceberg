# The Brass Tube

<!-- ikb
:: c:pip [Char committed] {"name":"Pip"}
:: c:uncle [Char committed] {"name":"Uncle Arthur"}
:: v:pip [Voice committed] {"char_id":"c:pip","name":"Pip's eyes","person":"first","tense":"past"}
:: o:telescope [Object committed] {"aliases":["spyglass"],"name":"Brass telescope"}
says(v:pip, o:telescope, asserts) ^strange_tube [committed] {"angle":"unknowing","recognized_at":6,"t_page":1,"words":"He pulled out a gleaming brass flute with a round window in each end."}
-->
Uncle Arthur pulled out a gleaming brass flute with a round window in each end, drew it long with a soft click, and held the small end to his eye.

<!-- ikb
:: e:lesson [Event committed] {"actors":["c:uncle","c:pip"],"summary":"Uncle Arthur names the spyglass","t_page":6,"t_story":6}
says(c:uncle, o:telescope, names) ^named_tube [committed] {"event_id":"e:lesson","to":["c:pip"],"words":"That is a spyglass, Pip."}
-->
Five days later on the headland, Uncle Arthur placed it in my hands. "That is a spyglass, Pip," he said.

---

**Question:** `ikb slice told o:telescope` (and check reader view on page 1 shows the strange words with no `reader_knows` on `o:telescope`, hiding `o:telescope`, `asserts`, `angle`, `recognized_at`, and `v:pip`).
**Expected:** `^strange_tube` is marked `unlabelled: true` with `pages_until_recognized: 5`; `first_seen` is page 1, `first_named` is page 6 (`pages_until_named: 5`); reader view on page 1 shows `says(narrator) ^strange_tube` with the words only.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "told", "o:telescope", "--json"],
      "assertions": [
        {"path": "totals.unlabelled", "eq": 1},
        {"path": "notes.^strange_tube.unlabelled", "eq": true},
        {"path": "notes.^strange_tube.pages_until_recognized", "eq": 5},
        {"path": "notes.o:telescope.first_seen.page", "eq": 1},
        {"path": "notes.o:telescope.first_named.page", "eq": 6},
        {"path": "notes.o:telescope.pages_until_named", "eq": 5},
        {"path": "notes.o:telescope.order.0", "eq": "^strange_tube"},
        {"path": "notes.o:telescope.order.1", "eq": "^named_tube"},
        {"path": "dsl", "contains": "\"angle\":\"unknowing\""}
      ]
    },
    {
      "args": ["recall", "^strange_tube", "--mode", "reader", "--page", "1", "--json"],
      "assertions": [
        {"path": "label", "eq": "^strange_tube says(narrator)"},
        {"raw_contains": "gleaming brass flute with a round window in each end"},
        {"raw_not_contains": "o:telescope"},
        {"raw_not_contains": "asserts"},
        {"raw_not_contains": "unknowing"},
        {"raw_not_contains": "recognized_at"},
        {"raw_not_contains": "v:pip"},
        {"raw_not_contains": "Brass telescope"}
      ]
    }
  ]
}
-->
