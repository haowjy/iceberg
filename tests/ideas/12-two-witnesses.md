# The Shot at the Bridge

<!-- ikb
:: c:felix [Char committed] {"name":"Felix"}
:: c:ida [Char committed] {"name":"Ida"}
:: c:jonas [Char committed] {"name":"Jonas"}
:: c:magistrate [Char committed] {"name":"Magistrate"}
:: e:duel [Event committed] {"actors":["c:felix","c:ida"],"observers":["c:jonas"],"summary":"A pistol shot rings out on the stone bridge","t_page":1,"t_story":1}
-->
A single shot cracked over the fog on the stone bridge, and Felix fell against the parapet.

<!-- ikb
:: e:inquest [Event committed] {"actors":["c:magistrate","c:ida","c:jonas"],"summary":"The magistrate questions both witnesses","t_page":3,"t_story":3}
says(c:ida, e:duel, asserts) ^w_ida [committed] {"event_id":"e:inquest","to":["c:magistrate"],"words":"Felix drew first and fired straight into the fog."}
-->
"Felix drew first and fired straight into the fog," Ida testified without blinking.

<!-- ikb
says(c:jonas, e:duel, asserts) ^w_jonas [committed] {"t_page":4,"t_story":4,"to":["c:magistrate"],"words":"The shot came from the reeds before Felix touched his coat."}
-->
Jonas shook his head when his turn came. "The shot came from the reeds before Felix touched his coat."

---

**Question:** `ikb slice told e:duel`
**Expected:** Both witnesses' accounts (`^w_ida` by `c:ida` at page 3, `^w_jonas` by `c:jonas` at page 4) appear in page order on the single event `e:duel` without duplicating the event.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "told", "e:duel", "--json"],
      "assertions": [
        {"path": "totals.sayings", "eq": 2},
        {"path": "notes.e:duel.order.0", "eq": "^w_ida"},
        {"path": "notes.e:duel.order.1", "eq": "^w_jonas"},
        {"path": "notes.^w_ida.page", "eq": 3},
        {"path": "notes.^w_jonas.page", "eq": 4},
        {"path": "dsl", "contains": "says(c:ida, e:duel, asserts) ^w_ida"},
        {"path": "dsl", "contains": "says(c:jonas, e:duel, asserts) ^w_jonas"}
      ]
    }
  ]
}
-->
