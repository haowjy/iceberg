# The Moth

<!-- ikb
:: moth [Fact committed] {"text":"The Moth is the inspector who closes unlicensed night schools"}
:: stairs [Event committed] {"summary":"A warning","t_page":1,"mentions":["moth"]}
-->
“The Moth,” someone whispered up the stairs.

<!-- ikb
:: slate [Event committed] {"summary":"They hide the lessons","t_page":2}
slate -needs-> moth ^why [committed] {}
-->
In the kitchen all the children sat on their slates.

<!-- ikb
:: door [Event committed] {"summary":"A man enters","t_page":3}
-->
The man let himself in and sniffed. “Chalk?”

<!-- ikb
reader_knows(moth, 4, reliable) ^explain [committed] {}
-->
He had closed three night schools that month. The children called him the Moth because a light at any window brought him straight to it.

---

Does the reader have the explanation when the children sit down? Run `ikb slice needs slate`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice","needs","slate","--json"],
      "assertions": [
        {"path":"notes.^why.first_use","eq":1},
        {"path":"notes.^why.explained","eq":4},
        {"path":"notes.^why.told_by_then","eq":false}
      ]
    },
    {
      "args": ["slice","needs","moth","--json"],
      "assertions": [
        {"path":"order","eq":["moth","^why"]},
        {"path":"notes.^why.first_use","eq":1},
        {"path":"notes.^why.told_by_then","eq":false}
      ]
    }
  ]
}
-->
