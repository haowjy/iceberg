# Forwarding address

<!-- ikb
:: sal [Char committed] {"name":"Sal"}
:: leave [Want committed] {"owner":"sal","aim":"escape","text":"The farm","visibility":"secret","valid_from_story":2,"valid_until_story":5}
:: found [Want committed] {"owner":"sal","text":"Someone to come after her","valid_from_story":2}
believes(sal, found, unaware) ^blind [committed] {"acquisition":"initial","valid_from_story":2}
leave -opposes-> found ^split [committed] {}
-->
Sal had packed by candlelight, under the quilt so her sister wouldn't see. At the post office she wrote the boardinghouse address on a slip of paper and tucked it under the sugar bowl at home. In case a parcel came, she thought.

---

What does Sal keep from her sister and what does she keep from herself? Run `ikb slice wants sal`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice","wants","sal","--json"],
      "assertions": [
        {"path":"notes.leave.visibility","eq":"secret"},
        {"path":"notes.^blind.state","eq":"unaware"},
        {"path":"notes.^split.opponents","eq":["sal","sal"]}
      ]
    },
    {
      "args": ["slice","wants","leave","--json"],
      "assertions": [
        {"path":"notes.leave.visibility","eq":"secret"}
      ]
    }
  ]
}
-->
