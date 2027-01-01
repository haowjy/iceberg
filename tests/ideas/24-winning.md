# The house rule

<!-- ikb
:: habit [Scheme committed] {"name":"How my people win","clock":"none","steps":[{"name":"lose","means":"Give away the thing the opponent came for."},{"name":"win","means":"Keep the one thing the opponent overlooked."}]}
:: p:cards [Part committed] {"summary":"Cards","from_page":1}
plays(p:cards, habit, win) ^cards [committed] {}
-->
I let him win the boat at cards. My warrant was in the name of the boat.

<!-- ikb
:: p:land [Part committed] {"summary":"The boundary","from_page":3}
plays(p:land, habit, win) ^land [committed] {}
-->
My daughter signed the meadow over to the miller. He shook on it before he asked who owned the water.

<!-- ikb
:: p:house [Part committed] {"summary":"The cottage","from_page":6}
plays(p:house, habit, lose) ^lose [committed] {}
plays(p:house, habit, win) ^house [committed] {}
-->
My grandson sold the cottage for a pound. Read the deed. The stairs still belong to him.

---

How often do I end a scene by letting someone keep the useful bit? Run `ikb slice scheme habit`.

<!-- expect
{
  "checks": [{
    "args": ["slice", "scheme", "habit", "--json"],
    "assertions": [
      {"path":"notes.habit.storylines.0.repeated","eq":["win"]},
      {"path":"notes.habit.storylines.0.out_of_place","eq":[]},
      {"path":"notes.habit.storylines.0.ambiguous","eq":false},
      {"path":"notes.habit.storylines.0.steps.1.plays","eq":[{"what":"p:cards","page":1},{"what":"p:land","page":3},{"what":"p:house","page":6}]}
    ]
  }]
}
-->
