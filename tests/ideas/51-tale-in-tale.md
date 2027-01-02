# A Letter Inside a Winter Tale

<!-- ikb
:: c:host [Char committed] {"name":"Host"}
:: c:guest [Char committed] {"name":"Guest"}
:: c:mate [Char committed] {"name":"First Mate"}
:: c:pilot [Char committed] {"name":"Pilot"}
:: e:winter [Event committed] {"summary":"The host tells of the lost brig","teller":"c:host","observers":["c:guest"],"t_page":1,"t_story":50}
:: part:skip [Part committed] {"summary":"Three weeks pass between storms","from_page":2,"pace":"ellipsis"}
:: part:read [Part committed] {"summary":"The pilot reads the mate's log","from_page":3,"pace":"pause"}
:: e:voyage [Event committed] {"frame_id":"e:winter","summary":"The brig reaches the narrows","actors":["c:pilot"],"t_page":2,"t_story":10}
:: e:log [Event committed] {"frame_id":"e:winter","summary":"The mate's letter recounts the reef","teller":"c:mate","observers":["c:pilot"],"t_page":3,"t_story":11}
:: e:reef [Event committed] {"frame_id":"e:log","summary":"The keel strikes the reef","actors":["c:mate","c:pilot"],"t_page":4,"t_story":1}
-->
The host told his guest how the brig reached the narrows, and how the pilot opened the mate's letter describing the reef.

Inside `e:winter`, the nested tale `e:log` stays a tale; inside `e:log`, `e:reef` is the story itself.

<!-- expect
{
  "checks": [
    {
      "args": ["pov", "c:pilot", "--inside", "e:winter", "--page", "4", "--json"],
      "assertions": [
        {"path": "snapshot.nodes.e:voyage.frame_id", "eq": null},
        {"path": "snapshot.nodes.e:log.teller", "eq": "c:mate"},
        {"path": "snapshot.nodes.e:reef.frame_id", "eq": "e:log"},
        {"raw_not_contains": "e:winter"}
      ]
    },
    {
      "args": ["pov", "c:pilot", "--inside", "e:log", "--page", "4", "--json"],
      "assertions": [
        {"path": "snapshot.nodes.e:reef.frame_id", "eq": null},
        {"raw_not_contains": "e:voyage"},
        {"raw_not_contains": "e:log"}
      ]
    },
    {
      "args": ["slice", "tales", "--inside", "e:winter", "--json"],
      "assertions": [
        {"path": "order", "eq": ["e:log"]}
      ]
    },
    {
      "args": ["slice", "shape", "--json"],
      "assertions": [
        {"path": "notes.part:skip.pace", "eq": "ellipsis"},
        {"path": "notes.part:read.pace", "eq": "pause"}
      ]
    }
  ]
}
-->
