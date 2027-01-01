# The Harbor Gate

<!-- ikb
:: c:maren [Char committed] {"name":"Maren"}
:: c:watch [Char committed] {"name":"Watchman"}
:: p:gate [Place committed] {"name":"Harbor Gate"}
:: f:unlocked [Fact committed] {"text":"The harbor gate stood unlocked at midnight"}
:: f:nobody [Fact committed] {"role":"alibi","text":"Nobody passed the gate after curfew"}
f:unlocked -refutes-> f:nobody ^ref_nobody [committed] {}
:: e:check [Event committed] {"actors":["c:maren"],"location_id":"p:gate","summary":"Maren finds the gate unlocked","t_page":1,"t_story":1}
f:unlocked -about-> e:check ^about_check [committed] {}
believes(c:maren, f:unlocked, knows_true) ^maren_knows [committed] {"acquisition":"observed","source_event":"e:check","valid_from_story":1}
believes(c:maren, f:nobody, believes_false) ^maren_disbelieves [committed] {"acquisition":"inferred","valid_from_story":1}
-->
Maren reached the harbor gate before the bell struck twelve and found the iron bar resting on the cobbles, the latch unhooked.

<!-- ikb
:: e:question [Event committed] {"actors":["c:maren","c:watch"],"location_id":"p:gate","summary":"The watchman questions Maren","t_page":2,"t_story":2}
says(c:maren, f:unlocked, denies) ^deny_gate [committed] {"event_id":"e:question","to":["c:watch"],"words":"The gate was bolted tight when I came down the lane."}
says(c:maren, f:nobody, asserts) ^claim_nobody [committed] {"event_id":"e:question","to":["c:watch"],"words":"Not a soul went through after curfew."}
believes(c:watch, f:nobody, knows_true) ^watch_believes [committed] {"acquisition":"told_by","delivery_id":"^claim_nobody","valid_from_story":2}
-->
When the watchman raised his lantern, Maren kept her hands in her coat. "The gate was bolted tight when I came down the lane," she told him. "Not a soul went through after curfew." The watchman nodded and marked the log clean.

---

**Question:** `ikb slice voice c:maren` (and check that `ikb pov c:watch` sees both lines of dialogue she spoke, with `^deny_gate` showing only speaker and words — no target, no `denies`, no `lie`, no `f:unlocked`).
**Expected:** Both `^deny_gate` (denying a known fact) and `^claim_nobody` (asserting a believed-false claim) are flagged as `lie`, citing `^maren_knows` and `^maren_disbelieves`; `c:watch`'s POV shows `^claim_nobody` and `^deny_gate`'s words, and never contains `"lie"`, `"denies"`, or `f:unlocked`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "voice", "c:maren", "--json"],
      "assertions": [
        {"path": "totals.lies", "eq": 2},
        {"path": "totals.speech", "eq": 2},
        {"path": "totals.mistakes", "eq": 0},
        {"path": "notes.^deny_gate.kind", "eq": "speech"},
        {"path": "notes.^deny_gate.verdict", "eq": "lie"},
        {"path": "notes.^deny_gate.rests_on", "contains": "^maren_knows"},
        {"path": "notes.^claim_nobody.verdict", "eq": "lie"},
        {"path": "notes.^claim_nobody.rests_on", "contains": "^maren_disbelieves"}
      ]
    },
    {
      "args": ["pov", "c:watch", "--page", "2", "--json"],
      "assertions": [
        {"path": "snapshot.sayings.^claim_nobody.words", "eq": "Not a soul went through after curfew."},
        {"path": "snapshot.sayings.^deny_gate.speaker", "eq": "c:maren"},
        {"path": "snapshot.sayings.^deny_gate.words", "eq": "The gate was bolted tight when I came down the lane."},
        {"path": "snapshot.sayings.^deny_gate.target", "absent": true},
        {"path": "snapshot.sayings.^deny_gate.how", "absent": true},
        {"raw_not_contains": "\"lie\""},
        {"raw_not_contains": "\"denies\""},
        {"raw_not_contains": "f:unlocked"}
      ]
    }
  ]
}
-->
