# Bells under snow

<!-- ikb
:: paper [Scheme committed] {"name":"Field report","steps":[{"name":"abstract"},{"name":"introduction"},{"name":"methods"},{"name":"results"},{"name":"discussion"}]}
:: p:abstract [Part committed] {"summary":"Abstract","from_page":1}
plays(p:abstract, paper, abstract) ^abstract [committed] {}
-->
We tested whether snow cover changes the distance at which a bicycle bell can be heard.

<!-- ikb
:: p:end [Part committed] {"summary":"Discussion","from_page":2}
plays(p:end, paper, discussion) ^discussion [committed] {}
-->
The snow may have mattered less than the absence of traffic on the second morning.

<!-- ikb
:: p:method [Part committed] {"summary":"Methods","from_page":3}
plays(p:method, paper, methods) ^methods [committed] {}
-->
At ten-metre intervals along the towpath a listener raised a flag if she heard the bell.

<!-- ikb
:: p:results [Part committed] {"summary":"Results","from_page":4}
plays(p:results, paper, results) ^results [committed] {}
-->
The last flag rose at sixty metres on bare ground and eighty on snow.

---

Which section is absent, and which one appears early? Run `ikb slice scheme paper`.

<!-- expect
{
  "checks": [{
    "args": ["slice", "scheme", "paper", "--json"],
    "assertions": [
      {"path":"notes.paper.storylines.0.missing","eq":["introduction"]},
      {"path":"notes.paper.storylines.0.out_of_place","eq":["discussion"]},
      {"path":"notes.paper.storylines.0.ambiguous","eq":false},
      {"path":"notes.paper.storylines.0.steps.4.plays.0.page","eq":2}
    ]
  }]
}
-->
