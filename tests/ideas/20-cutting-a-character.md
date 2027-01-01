# The Ferryman's Boy

<!-- ikb
:: c:iris [Char committed] {"name":"Iris"}
:: c:boy [Char committed] {"name":"The ferryman's boy"}
:: p:ferry [Place committed] {"name":"The ferry"}
:: e:cross [Event committed] {"actors":["c:iris"],"location_id":"p:ferry","participants":["c:boy"],"summary":"Iris crosses and the boy counts her coins aloud","t_page":4,"t_story":4}
-->
"Four," said the boy, to the whole boat. "She's only got four."

<!-- ikb
:: e:robbed [Event committed] {"actors":["c:iris"],"summary":"Iris is robbed on the far bank","t_page":6,"t_story":6}
e:robbed -caused_by-> e:cross ^overheard [committed] {}
-->
They were waiting where the path bent. They knew it was four.

---

**Question:** Is the boy worth keeping? `ikb slice without c:boy`
**Expected:** The crossing needs someone else in it. Nothing falls: the robbery rests on the crossing, which can still happen. But it is the boy who says the number aloud, so whoever replaces him has to do that.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "without", "c:boy", "--json"],
      "assertions": [
        {"path": "totals.falls", "eq": 0},
        {"path": "totals.left_hanging", "eq": 1},
        {"path": "notes.e:cross.status", "eq": "left_hanging"},
        {"path": "notes.e:cross.lost.character", "contains": "c:boy"}
      ]
    },
    {
      "args": ["slice", "trace_back", "e:robbed", "--json"],
      "assertions": [
        {"raw_not_contains": "The ferryman's boy"}
      ]
    }
  ]
}
-->
