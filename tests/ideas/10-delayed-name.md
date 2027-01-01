# The Rider in Grey

<!-- ikb
:: c:halstead [Char committed] {"aliases":["Halstead"],"name":"Captain Halstead"}
:: c:clerk [Char committed] {"name":"Post Clerk"}
:: v:nar [Voice committed] {"name":"Narrator","person":"third","tense":"past"}
:: e:arrival [Event committed] {"actors":["c:halstead"],"summary":"A cloaked rider dismounts in the courtyard","t_page":1,"t_story":1}
says(v:nar, c:halstead, names) ^ep1 [committed] {"event_id":"e:arrival","words":"the rider in grey"}
-->
At dusk the rider in grey dismounted in the courtyard without speaking to the hostler.

<!-- ikb
says(v:nar, c:halstead, names) ^ep2 [committed] {"t_page":3,"words":"the tall stranger"}
-->
Two mornings later the tall stranger still sat alone in the corner booth, folding the newspaper along the same crease.

<!-- ikb
says(c:clerk, c:halstead, names) ^ep3 [committed] {"t_page":7,"words":"Captain Halstead"}
-->
Only when the mail coach arrived did the post clerk bow low and hand across the dispatch. "For you, Captain Halstead."

---

**Question:** `ikb slice told c:halstead`
**Expected:** `first_seen` is page 1, `first_named` is page 7 (`"Captain Halstead"`), `pages_until_named: 6`, and the two earlier epithets are recorded as `unlabelled`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "told", "c:halstead", "--json"],
      "assertions": [
        {"path": "notes.c:halstead.first_seen.page", "eq": 1},
        {"path": "notes.c:halstead.first_named.page", "eq": 7},
        {"path": "notes.c:halstead.pages_until_named", "eq": 6},
        {"path": "totals.unlabelled", "eq": 2},
        {"path": "totals.names", "eq": 3}
      ]
    }
  ]
}
-->
