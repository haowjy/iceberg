# After the draw

<!-- ikb
:: foyer [Part committed] {"summary":"The empty hook","from_page":1}
:: ask [Event committed] {"summary":"The hook is bare","t_page":1,"t_story":3}
:: heir [Thread committed] {"summary":"Who got the key?","setup_event_id":"ask","payoff_event_id":"key"}
-->
The draw was over. The hook was bare. Who had the key to the shop?

<!-- ikb
:: yard [Part committed] {"summary":"Lunch","from_page":2}
-->
In the yard a sparrow tugged a strand of spaghetti out of the bin.

<!-- ikb
:: desk [Part committed] {"summary":"Two envelopes","from_page":3}
:: clue [Event committed] {"summary":"The twins drew blanks","t_page":3,"t_story":4}
heir -depends_on-> clue ^narrow [committed] {}
-->
The twins had left their envelopes on the desk, each with a folded blank inside.

<!-- ikb
:: draw [Part committed] {"summary":"That morning","from_page":4}
:: key [Event committed] {"summary":"Jo gets the key","t_page":4,"t_story":2}
-->
That morning Jo had taken the thin one and felt the teeth through the paper.

Run `ikb slice questions heir` to follow the question across the scenes.

<!-- expect
{
  "checks": [
    {
      "args": ["slice","questions","--json"],
      "assertions": [
        {"path":"order","eq":["heir"]},
        {"path":"notes.heir.kind","eq":"curiosity"}
      ]
    },
    {
      "args": ["slice","questions","heir","--json"],
      "assertions": [
        {"path":"notes.foyer.action","eq":"opens"},
        {"path":"notes.yard.action","eq":"leaves alone"},
        {"path":"notes.desk.action","eq":"moves"},
        {"path":"notes.draw.action","eq":"answers"}
      ]
    }
  ]
}
-->
