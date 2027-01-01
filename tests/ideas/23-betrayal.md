# The key

<!-- ikb
:: escape [Scheme committed] {"name":"Escape","steps":[{"name":"shelter","by":"helper"},{"name":"betrayal","by":"villain"}],"roles":["helper","villain"]}
:: c:ada [Char committed] {"name":"Ada"}
:: c:reeve [Char committed] {"name":"The reeve"}
plays(c:ada, escape, helper) ^helper [committed] {}
plays(c:reeve, escape, villain) ^villain [committed] {}
:: e:loft [Event committed] {"summary":"Ada hides Tom in her loft","actors":["c:ada"],"t_page":1}
plays(e:loft, escape, shelter) ^shelter [committed] {}
-->
Ada locked Tom in the loft from outside. “They'll see the padlock and go right by.”

<!-- ikb
:: e:key [Event committed] {"summary":"Ada gives the reeve the key","actors":["c:ada"],"participants":["c:reeve"],"t_page":2}
plays(e:key, escape, betrayal) ^betray [committed] {}
-->
Through a knot in the boards he watched her press the key into the reeve's palm. She curled his fingers round it, one by one.

---

Who gives Tom away? The reeve is present. Ada acts. Run `ikb slice scheme escape`.

<!-- expect
{
  "checks": [{
    "args": ["slice", "scheme", "escape", "--json"],
    "assertions": [
      {"path":"notes.escape.storylines.0.steps.0.plays","eq":[{"what":"e:loft","page":1}]},
      {"path":"notes.escape.storylines.0.steps.1.by","eq":"villain"},
      {"path":"notes.escape.storylines.0.steps.1.plays.0.instead","eq":["c:ada"]},
      {"path":"notes.escape.storylines.0.roles.helper.0.what","eq":"c:ada"},
      {"path":"notes.escape.storylines.0.roles.villain.0.what","eq":"c:reeve"},
      {"path":"notes.escape.storylines.0.vacant","eq":[]},
      {"path":"notes.escape.storylines.0.out_of_place","eq":[]}
    ]
  }]
}
-->
