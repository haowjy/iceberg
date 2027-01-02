# Count the windows

<!-- ikb
:: nan [Char committed] {"name":"Nan"}
:: pip [Char committed] {"name":"Pip"}
:: bedtime [Event committed] {"summary":"Nan tells Pip the tale of the glass hare","teller":"nan","observers":["pip"],"t_page":1,"t_story":9}
:: way [Event committed] {"summary":"The hare finds his mother","frame_id":"bedtime","t_page":2,"t_story":1}
-->
“Count three lit windows,” Nan said, tucking the blanket under his chin. “At the fourth the little glass hare tapped with his paw. His mother opened the door.”

<!-- ikb
believes(pip, way, knows_true) ^map [committed] {"acquisition":"inferred","modality":"lens","source_event":"bedtime","value":"I can find Mum the same way","valid_from_page":3}
:: walk [Event committed] {"summary":"Pip counts windows","actors":["pip"],"t_page":3,"t_story":10}
walk -caused_by-> ^map ^out [committed] {}
-->
Pip got his boots on without undoing the laces. The chemist had two windows. He stood on the kerb a long time deciding whether they counted as one.

Run `ikb slice tales bedtime` for Pip’s reading and `ikb slice trace_forward bedtime` for what he does.

<!-- expect
{
  "checks": [
    {
      "args": ["slice","tales","bedtime","--json"],
      "assertions": [
        {"path":"notes.bedtime.heard_by","eq":["pip"]},
        {"path":"notes.bedtime.teller","eq":"nan"},
        {"path":"notes.way.inside","eq":"bedtime"},
        {"path":"notes.^map.modality","eq":"lens"},
        {"path":"notes.^map.value","eq":"I can find Mum the same way"},
        {"path":"notes.walk.because_of","eq":["^map"]}
      ]
    },
    {
      "args": ["slice","trace_forward","bedtime","--json"],
      "assertions": [
        {"path":"order","contains":"walk"}
      ]
    },
    {
      "args": ["pov","pip","--json"],
      "assertions": [
        {"path":"snapshot.nodes.bedtime.teller","eq":"nan"},
        {"path":"snapshot.nodes.way.frame_id","eq":"bedtime"}
      ]
    }
  ]
}
-->
