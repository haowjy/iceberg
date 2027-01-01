# One berth

<!-- ikb
:: kit [Char committed] {"name":"Kit"}
:: mo [Char committed] {"name":"Mo"}
:: sail [Want committed] {"owner":"kit","text":"A berth on the Swan","valid_from_page":1}
:: stay [Want committed] {"owner":"mo","aim":"keep","text":"Her berth on the Swan","valid_from_page":1}
sail -opposes-> stay ^rivals [committed] {}
:: ask [Event committed] {"summary":"Kit asks for a trial","t_page":2}
ask -caused_by-> sail ^why [committed] {}
ask -advances-> sail ^trial [committed] {}
-->
Kit went down to the Swan with a sack of potatoes. “Time me,” she told the cook.

<!-- ikb
:: hire [Event committed] {"summary":"The cook hires Kit in Mo’s place","t_page":3}
hire -grants-> sail ^hire [committed] {}
hire -costs-> stay ^sack [committed] {}
-->
By the time Mo brought the second bucket, the cook had given Kit her apron. He let Mo keep the tips in the pocket.

---

Who paid for Kit's success? Run `ikb slice wants hire`. Why did she go down to the ship in the first place? Try `ikb slice without sail`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice","wants","hire","--json"],
      "assertions": [
        {"path":"order","eq":["hire","^hire","^sack"]},
        {"path":"notes.^hire.owner","eq":"kit"},
        {"path":"notes.^hire.effect","eq":"grants"},
        {"path":"notes.^sack.owner","eq":"mo"},
        {"path":"notes.^sack.effect","eq":"costs"}
      ]
    },
    {
      "args": ["slice","wants","sail","--json"],
      "assertions": [
        {"path":"order","eq":["sail","^trial","^hire","^rivals","stay"]},
        {"path":"notes.^rivals.opponents","eq":["kit","mo"]},
        {"path":"notes.^trial.page","eq":2}
      ]
    },
    {
      "args": ["slice","without","sail","--json"],
      "assertions": [
        {"path":"notes.ask.status","eq":"falls"},
        {"path":"notes.ask.lost.cause","eq":["sail"]},
        {"path":"notes.hire","absent":true}
      ]
    },
    {
      "args": ["slice","without","kit","--json"],
      "assertions": [
        {"path":"notes.sail.status","eq":"falls"},
        {"path":"notes.ask.status","eq":"falls"}
      ]
    }
  ]
}
-->
