# The Swan-Geese

<!-- ikb
:: c:girl [Char committed] {"name":"The sister"}
plays(c:girl, propp, hero) ^girl-hero [committed] {}
:: c:boy [Char committed] {"name":"Her little brother"}
plays(c:boy, propp, sought) ^boy-sought [committed] {}
:: c:geese [Char committed] {"name":"The swan-geese"}
plays(c:geese, propp, villain) ^geese-villain [committed] {}
plays(c:geese, propp, dispatcher) ^geese-dispatcher [committed] {}
:: c:yaga [Char committed] {"name":"Baba Yaga"}
plays(c:yaga, propp, villain) ^yaga-villain [committed] {}
:: c:oven [Char committed] {"name":"The oven"}
plays(c:oven, propp, donor) ^oven-donor [committed] {}
plays(c:oven, propp, helper) ^oven-helper [committed] {}
:: c:apple [Char committed] {"name":"The apple tree"}
plays(c:apple, propp, donor) ^apple-donor [committed] {}
plays(c:apple, propp, helper) ^apple-helper [committed] {}
:: c:brook [Char committed] {"name":"The brook"}
plays(c:brook, propp, donor) ^brook-donor [committed] {}
plays(c:brook, propp, helper) ^brook-helper [committed] {}
:: c:hedgehog [Char committed] {"name":"The hedgehog"}
plays(c:hedgehog, propp, donor) ^hedgehog-donor [committed] {}
plays(c:hedgehog, propp, helper) ^hedgehog-helper [committed] {}
:: e:promise [Event committed] {"summary":"A warning sweetened with presents","t_page":1}
plays(e:promise, propp, interdiction) ^promise [committed] {}
:: e:parents [Event committed] {"summary":"The parents leave for work","t_page":2}
plays(e:parents, propp, absentation) ^parents [committed] {}
:: e:street [Event committed] {"summary":"She forgets and runs out to play","t_page":3,"actors":["c:girl"]}
plays(e:street, propp, violation) ^street [committed] {}
:: e:theft [Event committed] {"summary":"The birds carry off her brother","t_page":4,"actors":["c:geese"]}
plays(e:theft, propp, villainy-or-lack) ^theft [committed] {}
-->
“If you stay in the yard and mind your brother, I'll bring you a bun. And a kerchief. And we'll make you a dress.”

Her parents went off to work. The girl had just put the little boy down in the grass when somebody called her out to play. Down came the swan-geese. Up went the boy.

<!-- ikb
:: e:grass [Event committed] {"summary":"His empty place tells her something is wrong","t_page":5}
plays(e:grass, propp, mediation) ^grass [committed] {}
:: e:field [Event committed] {"summary":"She goes out to look for him","t_page":6,"actors":["c:girl"]}
plays(e:field, propp, counteraction) ^field [committed] {}
plays(e:field, propp, departure) ^field1 [committed] {}
:: e:wings [Event committed] {"summary":"The birds give away what happened","t_page":7,"actors":["c:geese"]}
-->
She came back to a patch of flattened grass. She called, cried, called again. Out in the fields she caught a last wink of white above the wood. Those birds! Everybody knew whose children they'd had already.

<!-- ikb
:: e:oven-asks [Event committed] {"summary":"The oven offers food","t_page":8,"actors":["c:oven"]}
plays(e:oven-asks, propp, test) ^oven-asks [committed] {}
:: e:oven-no [Event committed] {"summary":"The girl refuses the oven","t_page":9,"actors":["c:girl"]}
plays(e:oven-no, propp, reaction) ^oven-no [committed] {"reversed":true}
:: e:apple-asks [Event committed] {"summary":"The apple offers food","t_page":10,"actors":["c:apple"]}
plays(e:apple-asks, propp, test) ^apple-asks [committed] {}
:: e:apple-no [Event committed] {"summary":"The girl refuses the apple","t_page":11,"actors":["c:girl"]}
plays(e:apple-no, propp, reaction) ^apple-no [committed] {"reversed":true}
:: e:brook-asks [Event committed] {"summary":"The brook offers food","t_page":12,"actors":["c:brook"]}
plays(e:brook-asks, propp, test) ^brook-asks [committed] {}
:: e:brook-no [Event committed] {"summary":"The girl refuses the brook","t_page":13,"actors":["c:girl"]}
plays(e:brook-no, propp, reaction) ^brook-no [committed] {"reversed":true}
-->
“Which way did they go?”

The oven wanted her to try a rye pie first. She laughed. “At home we leave the wheat ones on the plate.”

She had much the same answer for a tree with sour apples and a brook with milk running between banks of jelly.

<!-- ikb
:: e:foot [Event committed] {"summary":"A hedgehog lies in reach of her foot","t_page":14,"actors":["c:hedgehog"]}
plays(e:foot, propp, test) ^foot [committed] {}
:: e:spines [Event committed] {"summary":"She spares him for fear of the prickles","t_page":15,"actors":["c:girl"]}
plays(e:spines, propp, reaction) ^spines [committed] {}
:: e:path [Event committed] {"summary":"He points out the way","t_page":16,"actors":["c:hedgehog"]}
plays(e:path, propp, receipt) ^path [committed] {}
plays(e:path, propp, guidance) ^path1 [committed] {}
-->
She lifted a foot to kick a hedgehog out of her way. Then she thought of the holes he'd put in her toes.

“Did you see them go by?”

He pointed with his nose.

<!-- ikb
:: e:bench [Event committed] {"summary":"She snatches the boy while Yaga sits nearby","t_page":17,"actors":["c:girl"]}
plays(e:bench, propp, liquidation) ^bench [committed] {}
:: e:homeward [Event committed] {"summary":"She turns for home","t_page":18,"actors":["c:girl"]}
plays(e:homeward, propp, return) ^homeward [committed] {"implied":true}
:: e:chase [Event committed] {"summary":"The flock closes on the children","t_page":19,"actors":["c:geese"]}
plays(e:chase, propp, pursuit) ^chase [committed] {}
-->
Round and round on chicken legs went a hut. At each turn she could see Baba Yaga's clay leg, a bench, and on the bench her brother rolling golden apples. Next turn she slipped in and scooped him up.

Already the shadow of a wing was on her arm.

<!-- ikb
:: e:brook-again [Event committed] {"summary":"The brook renews the offer","t_page":20,"actors":["c:brook"]}
plays(e:brook-again, propp, test) ^brook-again [committed] {}
:: e:brook-yes [Event committed] {"summary":"The girl accepts the brook's food","t_page":21,"actors":["c:girl"]}
plays(e:brook-yes, propp, reaction) ^brook-yes [committed] {}
:: e:brook-hides [Event committed] {"summary":"The brook conceals the children","t_page":22,"actors":["c:brook"]}
plays(e:brook-hides, propp, receipt) ^brook-hides [committed] {}
plays(e:brook-hides, propp, rescue) ^brook-hides1 [committed] {}
:: e:apple-again [Event committed] {"summary":"The apple renews the offer","t_page":23,"actors":["c:apple"]}
plays(e:apple-again, propp, test) ^apple-again [committed] {}
:: e:apple-yes [Event committed] {"summary":"The girl accepts the apple's food","t_page":24,"actors":["c:girl"]}
plays(e:apple-yes, propp, reaction) ^apple-yes [committed] {}
:: e:apple-hides [Event committed] {"summary":"The apple conceals the children","t_page":25,"actors":["c:apple"]}
plays(e:apple-hides, propp, receipt) ^apple-hides [committed] {}
plays(e:apple-hides, propp, rescue) ^apple-hides1 [committed] {}
:: e:oven-again [Event committed] {"summary":"The oven renews the offer","t_page":26,"actors":["c:oven"]}
plays(e:oven-again, propp, test) ^oven-again [committed] {}
:: e:oven-yes [Event committed] {"summary":"The girl accepts the oven's food","t_page":27,"actors":["c:girl"]}
plays(e:oven-yes, propp, reaction) ^oven-yes [committed] {}
:: e:oven-hides [Event committed] {"summary":"The oven conceals the children","t_page":28,"actors":["c:oven"]}
plays(e:oven-hides, propp, receipt) ^oven-hides [committed] {}
plays(e:oven-hides, propp, rescue) ^oven-hides1 [committed] {}
-->
At the brook she drank. The bank folded over them. At the tree she ate. The branches swept the ground. At the oven she took a bite of rye pie and in they went, both of them, among the loaves.

By the time they got home the boy had crumbs in his hair.

---

Run `ikb slice scheme propp` with [the copyable Scheme](../../examples/propp.ikb). Where does the girl change her answer? Compare the first three reactions with the last three.

### Reading the numbered notes

Afanasyev, tale 64 as analysed in Vladimir Propp, *Morphology of the Folktale* (Russian edition, 1928), pp. 105–107. Page numbers in the records count beats in this retelling. The function names follow pp. 35–72 and the seven roles follow pp. 88–92. A talking tree or a flock can act, so each is a Char here.

- **p. 106, notes 1–6.** The family is the opening situation. The promise strengthens II, then the parents leave (I). Propp notes this possible inversion on p. 36. Forgetting motivates III. The theft is VIII. Calling either I or II out of place leaves the same number in order.
- **7–10.** The empty yard gives a rudiment of IX. Calling and crying elaborate it. Her run into the field combines X and XI. The glimpse of the flock tells her belatedly who did it. I give the birds the dispatcher's role as Propp does, treating this as the completion of IX rather than a second summons.
- **11–13 and the continuation on p. 107.** Meeting the oven introduces a donor. The offer and haughty answer are XII and XIII in its negative form, repeated at the tree and brook. The scan skips a separate note 14.
- **15–19.** The exposed hedgehog tests without asking. She spares him and asks her question. His answer supplies help by showing the way (XII, XIII, XIV combined with XV for the last act, see also pp. 89–90).
- **20–24.** The hut and Yaga's appearance identify the villain. The boy and his gold identify the person sought. These details add no functions (p. 105). Taking the boy back by stealth is XIX, also described on pp. 61–62. The sister herself does the helper's work here (p. 92).
- **25–27.** Propp explicitly supplies XX by implication before the flying pursuit XXI (p. 64). On the way back each donor tests again, gets a positive answer and gives aid by hiding the children (XII, XIII, XIV with XXII). I use the oven as the last refuge from p. 65, where Propp names all three for tale 64. The scan on p. 107 repeats a tree. Getting home adds no incognito arrival.

The test below checks every occupied step against those notes, including the combined acts, and accounts for the other functions.

<!-- expect
{
  "include": "propp.ikb",
  "checks": [{
    "args": ["slice", "scheme", "propp", "--json"],
    "assertions": [
      {"path":"notes.propp.storylines.0.ambiguous","eq":true},
      {"path":"notes.propp.storylines.0.out_of_place","eq":["interdiction"]},
      {"path":"notes.propp.storylines.0.vacant","eq":["false-hero"]},
      {"path":"notes.propp.storylines.0.multiple_roles.c:geese","eq":["villain","dispatcher"]},
      {"path":"notes.propp.storylines.0.repeated","eq":["test","reaction","receipt","rescue"]},
      {"path":"notes.propp.storylines.0.optional_missing","eq":["reconnaissance","delivery","trickery","complicity","struggle","branding","victory","unrecognized-arrival","claims","task","solution","recognition","exposure","transfiguration","punishment","wedding"]},
      {"path":"notes.propp.storylines.0.steps.0.plays","eq":[{"what":"e:parents","page":2}]},
      {"path":"notes.propp.storylines.0.steps.1.plays","eq":[{"what":"e:promise","page":1}]},
      {"path":"notes.propp.storylines.0.steps.2.plays","eq":[{"what":"e:street","page":3}]},
      {"path":"notes.propp.storylines.0.steps.7.plays","eq":[{"what":"e:theft","page":4}]},
      {"path":"notes.propp.storylines.0.steps.8.plays","eq":[{"what":"e:grass","page":5}]},
      {"path":"notes.propp.storylines.0.steps.9.plays","eq":[{"what":"e:field","page":6}]},
      {"path":"notes.propp.storylines.0.steps.10.plays","eq":[{"what":"e:field","page":6}]},
      {"path":"notes.propp.storylines.0.steps.11.plays","eq":[{"what":"e:oven-asks","page":8},{"what":"e:apple-asks","page":10},{"what":"e:brook-asks","page":12},{"what":"e:foot","page":14},{"what":"e:brook-again","page":20},{"what":"e:apple-again","page":23},{"what":"e:oven-again","page":26}]},
      {"path":"notes.propp.storylines.0.steps.12.plays","eq":[{"what":"e:oven-no","page":9,"reversed":true},{"what":"e:apple-no","page":11,"reversed":true},{"what":"e:brook-no","page":13,"reversed":true},{"what":"e:spines","page":15},{"what":"e:brook-yes","page":21},{"what":"e:apple-yes","page":24},{"what":"e:oven-yes","page":27}]},
      {"path":"notes.propp.storylines.0.steps.13.plays","eq":[{"what":"e:path","page":16},{"what":"e:brook-hides","page":22},{"what":"e:apple-hides","page":25},{"what":"e:oven-hides","page":28}]},
      {"path":"notes.propp.storylines.0.steps.14.plays","eq":[{"what":"e:path","page":16}]},
      {"path":"notes.propp.storylines.0.steps.18.plays","eq":[{"what":"e:bench","page":17,"instead":["c:girl"]}]},
      {"path":"notes.propp.storylines.0.steps.19.plays","eq":[{"what":"e:homeward","page":18,"implied":true}]},
      {"path":"notes.propp.storylines.0.steps.20.plays","eq":[{"what":"e:chase","page":19}]},
      {"path":"notes.propp.storylines.0.steps.21.plays","eq":[{"what":"e:brook-hides","page":22},{"what":"e:apple-hides","page":25},{"what":"e:oven-hides","page":28}]}
    ]
  }]
}
-->
