# The Captain's Tale

<!-- ikb
:: c:traveler [Char committed] {"name":"Traveler"}
:: c:captain [Char committed] {"name":"Captain Ward"}
:: v:frame [Voice committed] {"char_id":"c:traveler","name":"Traveler's frame","person":"first","tense":"past"}
:: v:captain [Voice committed] {"char_id":"c:captain","name":"Captain's yarn","person":"first","tense":"past","to":"c:traveler"}
:: e:hearth [Event committed] {"actors":["c:traveler","c:captain"],"staging_mode":"frame","summary":"The captain begins his tale by the inn fire","t_page":1,"t_story":20}
:: part:inn [Part committed] {"distance":3,"dominant":"e:hearth","from_page":1,"seen_by":"c:traveler","summary":"Night at the harbour inn","voice":"v:frame"}
-->
Rain lashed the shutters of the harbour inn as Captain Ward leaned toward the fire and began his story.

<!-- ikb
:: part:tale [Part committed] {"distance":5,"from_page":2,"parent_id":"part:inn","seen_by":"c:captain","summary":"The captain's embedded voyage","voice":"v:captain"}
:: e:harbor_out [Event committed] {"actors":["c:captain"],"staging_mode":"flashback","summary":"Captain Ward sails out before dawn","t_page":2,"t_story":1}
-->
"We weighed anchor before dawn," he told me, "with no barometer left on board."

<!-- ikb
:: part:storm [Part committed] {"from_page":3,"parent_id":"part:tale","summary":"The gale off the shoals"}
:: e:shipwreck [Event committed] {"actors":["c:captain"],"staging_mode":"flashback","summary":"The mast snaps in the gale","t_page":3,"t_story":2}
-->
"By nightfall the mainmast snapped clean at the deck, and I clung to the wheel alone."

<!-- ikb
:: part:after [Part committed] {"from_page":5,"parent_id":"part:inn","summary":"Silence returns to the inn"}
:: e:closing [Event committed] {"actors":["c:traveler","c:captain"],"staging_mode":"frame","summary":"The captain sets down his mug","t_page":5,"t_story":21}
-->
Captain Ward set his tin mug on the mantle, and only the rain answered him.

---

**Question:** `ikb slice shape`, `ikb slice shape part:inn`, and `ikb slice shape part:tale` (and check `ikb check` produces no false `part-seen-by-absent` warning on `e:shipwreck` even though `c:traveler` is absent from the embedded tale).
**Expected:** `part:inn` carries `voice: "v:frame"`, `seen_by: "c:traveler"`, `distance: 3`, `dominant: "e:hearth"`; under `part:inn`, `part:tale` switches to `v:captain`/`c:captain`/5 and `part:after` inherits `v:frame`/`c:traveler`/3; under `part:tale`, `part:storm` inherits `v:captain`/`c:captain`/5.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "shape", "--json"],
      "assertions": [
        {"path": "notes.part:inn.voice", "eq": "v:frame"},
        {"path": "notes.part:inn.seen_by", "eq": "c:traveler"},
        {"path": "notes.part:inn.distance", "eq": 3},
        {"path": "notes.part:inn.dominant", "eq": "e:hearth"},
        {"path": "notes.part:inn.parts", "eq": 2}
      ]
    },
    {
      "args": ["slice", "shape", "part:inn", "--json"],
      "assertions": [
        {"path": "notes.part:tale.voice", "eq": "v:captain"},
        {"path": "notes.part:tale.seen_by", "eq": "c:captain"},
        {"path": "notes.part:tale.distance", "eq": 5},
        {"path": "notes.part:after.voice", "eq": "v:frame"},
        {"path": "notes.part:after.seen_by", "eq": "c:traveler"},
        {"path": "notes.part:after.distance", "eq": 3}
      ]
    },
    {
      "args": ["slice", "shape", "part:tale", "--json"],
      "assertions": [
        {"path": "notes.part:storm.voice", "eq": "v:captain"},
        {"path": "notes.part:storm.seen_by", "eq": "c:captain"},
        {"path": "notes.part:storm.distance", "eq": 5}
      ]
    }
  ]
}
-->
