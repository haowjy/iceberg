# High Water

<!-- ikb
:: c:nora [Char committed] {"name":"Nora"}
:: v:nar [Voice committed] {"name":"Narrator","person":"third","tense":"past"}
:: i:flood [Image committed] {"name":"Flood"}
:: f:grief [Fact committed] {"text":"Nora hides her grief after the funeral"}
says(v:nar, f:grief, likens) ^fig_flood [committed] {"as":"i:flood","form":"simile","ground":"overwhelming sorrow","t_page":1,"words":"Grief pressed behind her ribs like a flood."}
-->
All autumn Nora spoke softly and kept the shutters latched, though grief pressed behind her ribs like a flood.

<!-- ikb
:: e:levee [Event committed] {"actors":["c:nora"],"summary":"The river levee breaks and floods the valley","t_page":8,"t_story":8}
e:levee -evokes-> i:flood ^real_flood [committed] {"props":{"ground":"literal inundation","real":true}}
-->
In March the river levee gave way above the mill, and brown water poured across the threshold of the house.

---

**Question:** `ikb slice image i:flood`
**Expected:** Shows the figurative comparison at page 1 (`^fig_flood`) followed by the real event at page 8 (`^real_flood` via `evokes` with `props.real: true`), and reports `is_real_thing: true` citing `e:levee`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "image", "i:flood", "--json"],
      "assertions": [
        {"path": "totals.appearances", "eq": 2},
        {"path": "notes.i:flood.is_real_thing", "eq": true},
        {"path": "notes.i:flood.real_things.0.record_id", "eq": "e:levee"},
        {"path": "notes.i:flood.order.0", "eq": "^fig_flood"},
        {"path": "notes.i:flood.order.1", "eq": "^real_flood"},
        {"path": "notes.^fig_flood.kind", "eq": "likens"},
        {"path": "notes.^real_flood.kind", "eq": "evokes"},
        {"path": "notes.^real_flood.real", "eq": true}
      ]
    }
  ]
}
-->
