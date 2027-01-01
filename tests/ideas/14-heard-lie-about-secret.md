# The Third Chime

<!-- ikb
:: c:sable [Char committed] {"name":"Sable"}
:: c:tomas [Char committed] {"name":"Tomas"}
:: p:hall [Place committed] {"name":"Clock Hall"}
:: f:cipher [Fact committed] {"text":"The vault opens on the third chime","visibility":"secret"}
delivery(c:sable, initial_fact) ^d_cipher [committed] {"fact_id":"f:cipher","summary":"Sable memorized the vault mechanism"}
believes(c:sable, f:cipher, knows_true) ^b_cipher [committed] {"acquisition":"initial","delivery_id":"^d_cipher","valid_from_story":1}
-->
Sable knew the lock's secret before she ever crossed the threshold of the Clock Hall.

<!-- ikb
:: e:hall [Event committed] {"actors":["c:sable","c:tomas"],"location_id":"p:hall","summary":"Tomas asks Sable about the chime in the hall","t_page":2,"t_story":2}
says(c:sable, f:cipher, denies) ^vault_lie [committed] {"event_id":"e:hall","to":["c:tomas"],"words":"The vault never opens at night; the chime is just an old clock."}
-->
"The vault never opens at night; the chime is just an old clock," Sable told Tomas beneath the stairwell.

---

**Question:** `ikb slice voice c:sable`, `ikb pov c:tomas --page 2`, and `ikb recall ^vault_lie --mode pov --pov c:tomas --page 2`.
**Expected:** Author's `slice voice c:sable` flags `^vault_lie` as a `lie` resting on `^b_cipher`. Tomas's POV shows who spoke (`c:sable`) and the words he heard, with neither `target` nor `how` and zero leak of `f:cipher`, its text, or that it was a lie.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "voice", "c:sable", "--json"],
      "assertions": [
        {"path": "totals.lies", "eq": 1},
        {"path": "totals.speech", "eq": 1},
        {"path": "notes.^vault_lie.kind", "eq": "speech"},
        {"path": "notes.^vault_lie.verdict", "eq": "lie"},
        {"path": "notes.^vault_lie.rests_on", "contains": "^b_cipher"}
      ]
    },
    {
      "args": ["pov", "c:tomas", "--page", "2", "--json"],
      "assertions": [
        {"path": "snapshot.sayings.^vault_lie.speaker", "eq": "c:sable"},
        {"path": "snapshot.sayings.^vault_lie.words", "eq": "The vault never opens at night; the chime is just an old clock."},
        {"path": "snapshot.sayings.^vault_lie.target", "absent": true},
        {"path": "snapshot.sayings.^vault_lie.how", "absent": true},
        {"raw_not_contains": "f:cipher"},
        {"raw_not_contains": "third chime"},
        {"raw_not_contains": "\"denies\""},
        {"raw_not_contains": "\"lie\""}
      ]
    },
    {
      "args": ["recall", "^vault_lie", "--mode", "pov", "--pov", "c:tomas", "--page", "2", "--json"],
      "assertions": [
        {"path": "label", "eq": "^vault_lie says(c:sable)"},
        {"raw_contains": "The vault never opens at night; the chime is just an old clock."},
        {"raw_not_contains": "f:cipher"},
        {"raw_not_contains": "third chime"},
        {"raw_not_contains": "denies"},
        {"raw_not_contains": "\"lie\""}
      ]
    }
  ]
}
-->
