# Three Names for Soren

<!-- ikb
:: c:elena [Char committed] {"name":"Elena"}
:: c:soren [Char committed] {"name":"Soren"}
says(c:elena, c:soren, names) ^addr1 [committed] {"t_page":1,"to":["c:soren"],"words":"Your Excellency"}
-->
"If it pleases Your Excellency," Elena said, keeping her eyes on the marble step.

<!-- ikb
says(c:elena, c:soren, names) ^addr2 [committed] {"t_page":5,"to":["c:soren"],"words":"Soren"}
-->
By the fifth day on the road she dropped the title. "Pass the canteen, Soren."

<!-- ikb
says(c:elena, c:soren, names) ^addr3 [committed] {"t_page":9,"to":["c:soren"],"words":"you butcher"}
-->
When she saw the burned barracks she did not lower her voice. "You signed the order, you butcher."

---

**Question:** `ikb slice voice c:elena`
**Expected:** Lists what `c:elena` calls `c:soren` in page order: `"Your Excellency"` (page 1), `"Soren"` (page 5), `"you butcher"` (page 9).

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "voice", "c:elena", "--json"],
      "assertions": [
        {"path": "totals.names", "eq": 3},
        {"path": "notes.c:elena.name_order.c:soren.0", "eq": "^addr1"},
        {"path": "notes.c:elena.name_order.c:soren.1", "eq": "^addr2"},
        {"path": "notes.c:elena.name_order.c:soren.2", "eq": "^addr3"},
        {"path": "notes.^addr1.page", "eq": 1},
        {"path": "notes.^addr2.page", "eq": 5},
        {"path": "notes.^addr3.page", "eq": 9},
        {"path": "dsl", "contains": "\"words\":\"Your Excellency\""},
        {"path": "dsl", "contains": "\"words\":\"Soren\""},
        {"path": "dsl", "contains": "\"words\":\"you butcher\""}
      ]
    }
  ]
}
-->
