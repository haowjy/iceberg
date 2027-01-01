# The Clerk's Coat

<!-- ikb
:: c:tomas [Char committed] {"name":"Tomas"}
:: c:clerk [Char committed] {"name":"The Clerk"}
:: c:judge [Char committed] {"name":"Magistrate"}
:: f:clerk_home [Fact committed] {"text":"The clerk slept at home all night"}
:: f:clerk_dock [Fact committed] {"role":"claim","text":"The clerk walked the dock at midnight"}
f:clerk_home -refutes-> f:clerk_dock ^ref_dock [committed] {}
believes(c:tomas, f:clerk_dock, knows_true) ^tomas_sure [committed] {"acquisition":"inferred","valid_from_story":1}
-->
Through the rain, Tomas had seen a grey wool coat like the clerk's disappearing past the salt sheds, and he went to bed convinced of what he had seen. In truth, the clerk had never left his attic room.

<!-- ikb
:: e:hearing [Event committed] {"actors":["c:tomas","c:judge"],"summary":"Tomas testifies before the magistrate","t_page":3,"t_story":2}
says(c:tomas, f:clerk_dock, asserts) ^testimony [committed] {"event_id":"e:hearing","to":["c:judge"],"words":"I saw the clerk on the dock at midnight."}
-->
At the morning hearing, Tomas swore on the ledger. "I saw the clerk on the dock at midnight."

---

**Question:** `ikb slice voice c:tomas`
**Expected:** `^testimony` is worked out as a `mistake` (not a `lie`), resting on `^tomas_sure`, `f:clerk_dock`, `^ref_dock`, and `f:clerk_home`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "voice", "c:tomas", "--json"],
      "assertions": [
        {"path": "totals.lies", "eq": 0},
        {"path": "totals.mistakes", "eq": 1},
        {"path": "notes.^testimony.verdict", "eq": "mistake"},
        {"path": "notes.^testimony.rests_on", "contains": "^tomas_sure"},
        {"path": "notes.^testimony.rests_on", "contains": "f:clerk_home"}
      ]
    }
  ]
}
-->
