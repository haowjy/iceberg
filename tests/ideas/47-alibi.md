# The second showing

<!-- ikb
:: len [Char committed] {"name":"Len"}
:: dee [Char committed] {"name":"Dee"}
:: vault [Place committed] {"name":"Vault"}
:: cinema [Place committed] {"name":"Cinema"}
:: steal [Event committed] {"summary":"Len empties the vault","actors":["len"],"location_id":"vault","t_story":8,"t_page":1}
len -located_at-> vault ^there [committed] {"valid_from_story":8,"valid_until_story":9}
-->
At eight Len was on his knees in the vault, fishing the last roll of pennies out from under the shelf.

<!-- ikb
:: account [Event committed] {"summary":"Dee takes Len’s statement","teller":"len","observers":["dee"],"t_story":10,"t_page":2}
:: show [Event committed] {"summary":"Len sees the second showing","actors":["len"],"location_id":"cinema","frame_id":"account","true_in_story":false,"t_story":8,"t_page":2}
len -located_at-> cinema ^elsewhere [committed] {"frame_id":"account","valid_from_story":8,"valid_until_story":9}
:: rain [Event committed] {"summary":"The rain starts at nine","frame_id":"account","true_in_story":true,"t_story":9,"t_page":3}
believes(dee, show, knows_true) ^fooled [committed] {"acquisition":"lied_to","source_event":"account","value":"Len was at the cinema"}
believes(dee, rain, knows_true) ^learn [committed] {"acquisition":"told_by","source_event":"account","valid_from_page":3}
-->
“Eight o’clock show,” he said. “It started raining at nine. We could hear it on the tin roof over the stalls.”

Dee wrote down the time of the rain, which she hadn't known, and drew a line through Len’s name.

Run `ikb slice tales account`. Even the part that checks out stays in the statement.

<!-- expect
{
  "checks": [
    {
      "args": ["slice","tales","account","--json"],
      "assertions": [
        {"path":"notes.show.true_in_story","eq":false},
        {"path":"notes.rain.true_in_story","eq":true},
        {"path":"notes.^fooled.acquisition","eq":"lied_to"},
        {"path":"notes.^learn.acquisition","eq":"told_by"}
      ]
    },
    {
      "args": ["pov","dee","--story","10","--json"],
      "assertions": [
        {"path":"snapshot.nodes.account.teller","eq":"len"},
        {"path":"snapshot.nodes.show.frame_id","eq":"account"},
        {"raw_not_contains":"true_in_story"},
        {"raw_not_contains":"steal"},
        {"raw_not_contains":"vault"}
      ]
    },
    {
      "args": ["recall","steal","--mode","reader","--page","3","--json"],
      "assertions": [
        {"raw_not_contains":"cinema"}
      ]
    },
    {
      "args": ["slice","without","account","--json"],
      "assertions": [
        {"path":"notes.show.status","eq":"falls"},
        {"path":"notes.rain.status","eq":"falls"},
        {"path":"totals.assertions","eq":3}
      ]
    }
  ]
}
-->
