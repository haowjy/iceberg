# My Own Account

<!-- ikb
:: c:edgar [Char committed] {"name":"Edgar"}
:: v:edgar [Voice committed] {"char_id":"c:edgar","name":"Edgar's confession","person":"first","tense":"past"}
:: f:took_locket [Fact committed] {"text":"Edgar pocketed the silver locket","visibility":"secret"}
:: f:burned_letter [Fact committed] {"text":"Edgar burned his sister's letter","visibility":"secret"}
:: f:maid_locked [Fact committed] {"text":"The maid bolted the study door"}
:: f:wind_locked [Fact committed] {"role":"claim","text":"A draft slammed the study latch"}
f:maid_locked -refutes-> f:wind_locked ^ref_latch [committed] {}
delivery(c:edgar, initial_fact) ^d_locket [committed] {"fact_id":"f:took_locket","summary":"Edgar took it himself"}
delivery(c:edgar, initial_fact) ^d_letter [committed] {"fact_id":"f:burned_letter","summary":"Edgar burned it himself"}
believes(c:edgar, f:took_locket, knows_true) ^b_locket [committed] {"acquisition":"initial","delivery_id":"^d_locket"}
believes(c:edgar, f:burned_letter, knows_true) ^b_letter [committed] {"acquisition":"initial","delivery_id":"^d_letter"}
believes(c:edgar, f:wind_locked, knows_true) ^b_wind [committed] {"acquisition":"inferred"}
-->
You must believe me when I set this down, for my memory is clearer than any servant's gossip.

<!-- ikb
says(v:edgar, f:took_locket, denies) ^edgar_lie [committed] {"t_page":1,"words":"I never so much as touched the silver locket."}
says(v:edgar, f:burned_letter, hides) ^edgar_hide [committed] {"t_page":2,"words":"The hearth was cold, and nothing else of note happened before supper."}
says(v:edgar, f:wind_locked, asserts) ^edgar_mistake [committed] {"t_page":3,"words":"It was only the autumn wind that caught the study latch."}
-->
I never so much as touched the silver locket. The hearth was cold, and nothing else of note happened before supper. As for the study door, it was only the autumn wind that caught the study latch.

---

**Question:** `ikb slice voice v:edgar`
**Expected:** One `lie` (`^edgar_lie`), one `hidden_though_known` (`^edgar_hide`), and one `mistake` (`^edgar_mistake`) — unreliability worked out strictly by comparing `v:edgar`'s sayings against `c:edgar`'s beliefs and canon facts.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "voice", "v:edgar", "--json"],
      "assertions": [
        {"path": "totals.lies", "eq": 1},
        {"path": "totals.hidden_though_known", "eq": 1},
        {"path": "totals.mistakes", "eq": 1},
        {"path": "notes.^edgar_lie.verdict", "eq": "lie"},
        {"path": "notes.^edgar_hide.verdict", "eq": "hidden_though_known"},
        {"path": "notes.^edgar_mistake.verdict", "eq": "mistake"}
      ]
    }
  ]
}
-->
