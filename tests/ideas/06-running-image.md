# Three Fires

<!-- ikb
:: v:nar [Voice committed] {"name":"Narrator","person":"third","tense":"past"}
:: i:fire [Image committed] {"name":"Fire"}
:: i:ember [Image committed] {"name":"Ember","parent_id":"i:fire"}
:: o:cottage [Object committed] {"name":"Kitchen hearth"}
:: c:vera [Char committed] {"name":"Vera"}
:: e:reckoning [Event committed] {"actors":["c:vera"],"summary":"The council strips Vera's charter","t_page":9,"t_story":9}
says(v:nar, o:cottage, likens) ^fire_1 [committed] {"as":"i:ember","form":"simile","ground":"safe domestic warmth","t_page":1,"words":"The kitchen hearth glowed like a banked ember."}
-->
In winter the kitchen hearth glowed like a banked ember, keeping the frost off the stone.

<!-- ikb
says(v:nar, c:vera, likens) ^fire_2 [committed] {"as":"i:fire","form":"metaphor","ground":"reckless ambition","t_page":5,"words":"Vera carried fire in her sleeve."}
-->
By spring the clerks whispered that Vera carried fire in her sleeve and would burn through every alliance in the ward.

<!-- ikb
says(v:nar, e:reckoning, likens) ^fire_3 [committed] {"as":"i:ember","event_id":"e:reckoning","form":"metaphor","ground":"dying ruin","words":"All that remained of her charter was an ember in wet ash."}
-->
When the council broke her seal, all that remained of her charter was an ember in wet ash.

---

**Question:** `ikb slice image i:fire`
**Expected:** Includes nested `i:ember`, lists all 3 appearances in page order (`1`, `5`, `9`), showing `ground` shift from `"safe domestic warmth"` to `"reckless ambition"` to `"dying ruin"`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice", "image", "i:fire", "--json"],
      "assertions": [
        {"path": "totals.appearances", "eq": 3},
        {"path": "notes.i:fire.is_real_thing", "eq": false},
        {"path": "notes.i:fire.children.0", "eq": "i:ember"},
        {"path": "notes.i:fire.order.0", "eq": "^fire_1"},
        {"path": "notes.i:fire.order.1", "eq": "^fire_2"},
        {"path": "notes.i:fire.order.2", "eq": "^fire_3"},
        {"path": "notes.^fire_1.page", "eq": 1},
        {"path": "notes.^fire_2.page", "eq": 5},
        {"path": "notes.^fire_3.page", "eq": 9},
        {"path": "dsl", "contains": "\"ground\":\"safe domestic warmth\""},
        {"path": "dsl", "contains": "\"ground\":\"reckless ambition\""},
        {"path": "dsl", "contains": "\"ground\":\"dying ruin\""}
      ]
    }
  ]
}
-->
