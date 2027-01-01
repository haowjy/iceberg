# Wicker and Whalebone

<!-- ikb
:: v:nar [Voice committed] {"name":"Narrator","person":"third","tense":"past"}
:: i:cage [Image committed] {"name":"Cage"}
:: p:parsonage [Place committed] {"name":"The Parsonage"}
:: o:corset [Object committed] {"name":"Wedding corset"}
says(v:nar, p:parsonage, likens) ^cage_house [committed] {"as":"i:cage","form":"metaphor","ground":"enclosure","t_page":2,"words":"From the road the narrow parsonage looked like a wicker cage."}
-->
From the road the narrow parsonage looked like a wicker cage perched above the orchard wall.

<!-- ikb
says(v:nar, o:corset, likens) ^cage_dress [committed] {"as":"i:cage","form":"simile","ground":"restraint","t_page":6,"words":"The whalebone ribs closed around her waist like a cage."}
-->
On the morning of the wedding, the seamstress drew the laces tight until the whalebone ribs closed around her waist like a cage.

---

**Question:** `ikb slice image i:cage`
**Expected:** Reports `o:corset` and `p:parsonage` as an unlinked pair sharing `i:cage`, resting on `^cage_dress` and `^cage_house`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "image", "i:cage", "--json"],
      "assertions": [
        {"path": "totals.unlinked_pairs", "eq": 1},
        {"path": "notes.i:cage.unlinked_pairs.0.targets.0", "eq": "o:corset"},
        {"path": "notes.i:cage.unlinked_pairs.0.targets.1", "eq": "p:parsonage"},
        {"path": "notes.i:cage.unlinked_pairs.0.rests_on", "contains": "^cage_house"},
        {"path": "notes.i:cage.unlinked_pairs.0.rests_on", "contains": "^cage_dress"}
      ]
    }
  ]
}
-->
