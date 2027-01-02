# The Oilskin Coat

<!-- ikb
:: c:sara [Char committed] {"name":"Sara"}
:: c:warden [Char committed] {"name":"Warden Hale"}
:: v:nar [Voice committed] {"name":"Narrator","person":"third","tense":"past"}
:: e:crossing [Event committed] {"summary":"A figure in oilskin follows Sara over the footbridge","actors":["c:sara","c:warden"],"t_page":1,"t_story":1}
says(v:nar, c:warden, names) ^coat [committed] {"event_id":"e:crossing","words":"the man in the oilskin coat","recognized_at":4}
-->
Behind her on the footbridge, the man in the oilskin coat kept the same six paces.

<!-- ikb
:: e:unmask [Event committed] {"summary":"The hood falls back at the toll lamp","actors":["c:sara","c:warden"],"t_page":4,"t_story":2}
says(c:sara, c:warden, names) ^named [committed] {"event_id":"e:unmask","words":"Warden Hale"}
-->
Under the toll lamp he pushed the hood back. "Warden Hale," Sara said.

Until page 4, the reader view leaves `c:warden` out of `e:crossing` and out of `^coat`.

<!-- expect
{
  "checks": [
    {
      "args": ["recall", "e:crossing", "--mode", "reader", "--page", "2", "--json"],
      "assertions": [
        {"raw_not_contains": "c:warden"},
        {"raw_contains": "c:sara"}
      ]
    },
    {
      "args": ["find", "Hale", "--mode", "reader", "--page", "2", "--json"],
      "assertions": [
        {"path": "records", "eq": []}
      ]
    },
    {
      "args": ["recall", "^coat", "--mode", "reader", "--page", "2", "--json"],
      "assertions": [
        {"raw_contains": "the man in the oilskin coat"},
        {"raw_not_contains": "c:warden"}
      ]
    },
    {
      "args": ["recall", "e:crossing", "--mode", "reader", "--page", "4", "--json"],
      "assertions": [
        {"raw_contains": "c:warden"}
      ]
    },
    {
      "args": ["slice", "told", "c:warden", "--json"],
      "assertions": [
        {"path": "notes.^coat.pages_until_recognized", "eq": 3}
      ]
    }
  ]
}
-->
