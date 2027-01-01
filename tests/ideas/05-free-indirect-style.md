# The Parlor Call

<!-- ikb
:: c:clara [Char committed] {"name":"Clara"}
:: c:finch [Char committed] {"name":"Mr. Finch"}
:: v:nar [Voice committed] {"name":"Close third narrator","person":"third","tense":"past"}
:: part:parlor [Part committed] {"distance":4,"from_page":1,"seen_by":"c:clara","summary":"Mr. Finch calls at the parlor","voice":"v:nar"}
:: f:proposal [Fact committed] {"text":"Mr. Finch counts every lump of coal in his grate","visibility":"common"}
reader_knows(f:proposal, 1, reliable) ^r_prop [committed] {}
:: e:tea [Event committed] {"actors":["c:clara","c:finch"],"summary":"Clara pours tea for Mr. Finch","t_page":1,"t_story":1}
says(v:nar, f:proposal, asserts) ^fis [committed] {"colored_by":"c:clara","event_id":"e:tea","words":"As if any sensible woman would marry a man who counted the coals!"}
-->
Clara set the teapot down with a polite smile. As if any sensible woman would marry a man who counted the coals!

---

**Question:** `ikb slice voice v:nar` and `ikb slice shape` (and check reader view strips `colored_by` and anonymizes the narrator).
**Expected:** `slice voice v:nar` shows `^fis` with `colored_by: "c:clara"`; `slice shape` shows `part:parlor` has `voice: "v:nar"`, `seen_by: "c:clara"`, `distance: 4`; reader view shows the words spoken by `"narrator"` with no `colored_by`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "voice", "v:nar", "--json"],
      "assertions": [
        {"path": "totals.narration", "eq": 1},
        {"path": "notes.^fis.kind", "eq": "narration"},
        {"path": "notes.^fis.verdict", "eq": "matches_belief"},
        {"path": "dsl", "contains": "\"colored_by\":\"c:clara\""}
      ]
    },
    {
      "args": ["slice", "shape", "--json"],
      "assertions": [
        {"path": "notes.part:parlor.voice", "eq": "v:nar"},
        {"path": "notes.part:parlor.seen_by", "eq": "c:clara"},
        {"path": "notes.part:parlor.distance", "eq": 4}
      ]
    },
    {
      "args": ["recall", "^fis", "--mode", "reader", "--page", "1", "--json"],
      "assertions": [
        {"path": "label", "eq": "^fis says(narrator, f:proposal, asserts)"},
        {"raw_not_contains": "colored_by"},
        {"raw_not_contains": "v:nar"}
      ]
    }
  ]
}
-->
