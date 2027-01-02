# The Ferryman's Night

<!-- ikb
:: c:mara [Char committed] {"name":"Mara"}
:: c:eli [Char committed] {"name":"Eli"}
:: c:ferryman [Char committed] {"name":"Orrin"}
:: c:clerk [Char committed] {"name":"Clerk"}
:: p:inn [Place committed] {"name":"The Bell Inn"}
:: p:landing [Place committed] {"name":"North Landing"}
:: o:box [Object committed] {"name":"Tin Lockbox"}
:: f:debt [Fact committed] {"text":"Eli owes Mara two silver","visibility":"common"}
:: e:pour [Event committed] {"summary":"Mara pours cider for Eli","actors":["c:mara","c:eli"],"location_id":"p:inn","t_page":1,"t_story":90}
:: e:yarn [Event committed] {"summary":"Mara tells Eli about the winter ferry","teller":"c:mara","observers":["c:eli"],"location_id":"p:inn","t_page":1,"t_story":90}
:: part:inn [Part committed] {"summary":"By the stove","level":"scene","from_page":1,"pace":"scene"}
:: part:crossing [Part committed] {"summary":"Across the black water","level":"scene","from_page":2,"pace":"summary"}
:: part:dock [Part committed] {"summary":"The tin box opened","level":"scene","from_page":6,"pace":"scene"}
-->
Mara poured cider by the stove and began to tell Eli about the winter night Orrin answered the ferry bell.

<!-- ikb
:: e:board [Event committed] {"frame_id":"e:yarn","summary":"The clerk boards with a locked tin box","actors":["c:clerk","c:ferryman"],"location_id":"p:landing","mentions":["o:box"],"t_page":2,"t_story":1}
:: t:box [Thread committed] {"frame_id":"e:yarn","summary":"What is inside the tin box?","setup_event_id":"e:board","closed_by":["f:salt"]}
-->
"He came down to the landing in sleet," she said, "carrying a tin box he wouldn't let Orrin set on the bench."

<!-- ikb
:: e:open [Event committed] {"frame_id":"e:yarn","summary":"The clerk breaks the hasp and pours out salt","actors":["c:clerk"],"observers":["c:ferryman"],"location_id":"p:landing","mentions":["o:box"],"t_page":6,"t_story":5,"true_in_story":false}
:: f:salt [Fact committed] {"frame_id":"e:yarn","text":"The box holds coarse salt, not coin.","visibility":"secret","valid_from_story":1}
f:salt -about-> e:open ^spilled [committed] {"frame_id":"e:yarn"}
believes(c:ferryman, f:salt, knows_true) ^orrin_sees [committed] {"frame_id":"e:yarn","acquisition":"observed","source_event":"e:open"}
reader_knows(f:salt, 6, reliable) ^reader_salt [committed] {"frame_id":"e:yarn"}
-->
"At the far dock he pried the hasp himself, and out poured nothing but coarse salt."

Stand inside `e:yarn` to see Orrin's view across pages 2 to 6 on the tale's own clock, and check that `t:box` closes inside the tale.

<!-- expect
{
  "checks": [
    {
      "args": ["pov", "c:ferryman", "--inside", "e:yarn", "--page", "6", "--json"],
      "assertions": [
        {"path": "snapshot.nodes.e:board.summary", "eq": "The clerk boards with a locked tin box"},
        {"path": "snapshot.nodes.e:open.summary", "eq": "The clerk breaks the hasp and pours out salt"},
        {"path": "snapshot.nodes.e:open.frame_id", "eq": null},
        {"path": "snapshot.nodes.f:salt.text", "eq": "The box holds coarse salt, not coin."},
        {"raw_not_contains": "e:pour"},
        {"raw_not_contains": "e:yarn"},
        {"raw_not_contains": "f:debt"},
        {"raw_not_contains": "true_in_story"}
      ]
    },
    {
      "args": ["pov", "c:ferryman", "--inside", "e:yarn", "--story", "2", "--json"],
      "assertions": [
        {"path": "snapshot.nodes.e:board.t_story", "eq": 1},
        {"path": "snapshot.nodes.e:open", "absent": true},
        {"path": "snapshot.nodes.f:salt", "absent": true}
      ]
    },
    {
      "args": ["slice", "questions", "t:box", "--json"],
      "assertions": [
        {"path": "notes.t:box.answer", "eq": "f:salt"},
        {"path": "notes.t:box.answered", "eq": 6},
        {"path": "notes.part:dock.action", "eq": "answers"}
      ]
    },
    {
      "args": ["slice", "shape", "--json"],
      "assertions": [
        {"path": "notes.part:crossing.pace", "eq": "summary"},
        {"path": "notes.part:dock.pace", "eq": "scene"}
      ]
    },
    {
      "args": ["slice", "shape", "--inside", "e:yarn", "--json"],
      "assertions": [
        {"path": "notes.part:crossing.pace", "eq": "summary"},
        {"path": "notes.part:dock.pace", "eq": "scene"}
      ]
    }
  ]
}
-->
