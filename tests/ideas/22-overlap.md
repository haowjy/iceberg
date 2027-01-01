# Double entry

<!-- ikb
:: loan [Scheme committed] {"name":"A loan","steps":[{"name":"borrow","by":"debtor"},{"name":"repay","by":"debtor"}],"roles":["debtor"],"clock":"story"}
:: t:rent [Thread committed] {"summary":"Will Lin get her rent back?"}
:: t:coal [Thread committed] {"summary":"Will Hal get his coal money back?"}
:: c:jo [Char committed] {"name":"Jo"}
:: c:lin [Char committed] {"name":"Lin"}
plays(c:jo, loan, debtor) ^jo [committed] {"in":"t:rent"}
plays(c:lin, loan, debtor) ^lin [committed] {"in":"t:coal"}
:: e:rent [Event committed] {"summary":"Jo borrows Lin's rent","actors":["c:jo"],"t_page":1,"t_story":1}
plays(e:rent, loan, borrow) ^rent [committed] {"in":"t:rent"}
-->
On Monday Jo took the rent money from Lin's tin and left an IOU.

<!-- ikb
:: e:coin [Event committed] {"summary":"Jo returns the money","actors":["c:jo"],"t_page":2,"t_story":3}
plays(e:coin, loan, repay) ^coin [committed] {"in":"t:rent"}
-->
Wednesday he put the money back. The landlord's receipt was already in the tin.

<!-- ikb
:: e:coal [Event committed] {"summary":"Lin borrows from Hal","actors":["c:lin"],"t_page":3,"t_story":2}
plays(e:coal, loan, borrow) ^coal [committed] {"in":"t:coal"}
:: e:hal [Event committed] {"summary":"Lin pays Hal","actors":["c:lin"],"t_page":3,"t_story":4}
plays(e:hal, loan, repay) ^hal [committed] {"in":"t:coal"}
-->
Lin had caught Hal on his way to the coal yard on Tuesday. She paid him back Thursday, with the contents of the tin and a sack of kindling.

---

Did the debts overlap? Hal went cold a day before Jo paid up. Run `ikb slice scheme loan`.

<!-- expect
{
  "checks": [{
    "args": ["slice", "scheme", "loan", "--json"],
    "assertions": [
      {"path":"notes.loan.storylines.0.in","eq":"t:coal"},
      {"path":"notes.loan.storylines.0.steps.0.plays.0.story","eq":2},
      {"path":"notes.loan.storylines.0.steps.1.plays.0.story","eq":4},
      {"path":"notes.loan.storylines.1.in","eq":"t:rent"},
      {"path":"notes.loan.storylines.1.steps.0.plays.0.story","eq":1},
      {"path":"notes.loan.storylines.1.steps.1.plays.0.story","eq":3},
      {"path":"notes.loan.storylines.0.repeated","eq":[]},
      {"path":"notes.loan.storylines.1.repeated","eq":[]},
      {"path":"notes.loan.storylines.0.roles.debtor.0.what","eq":"c:lin"},
      {"path":"notes.loan.storylines.1.roles.debtor.0.what","eq":"c:jo"}
    ]
  }]
}
-->
