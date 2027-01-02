# Last post

<!-- ikb
:: aunt [Char committed] {"name":"Aunt Edie"}
:: lou [Char committed] {"name":"Lou"}
:: jack [Char committed] {"name":"Jack","frame_id":"train"}
:: guard [Char committed] {"name":"Guard","frame_id":"train"}
:: train [Event committed] {"summary":"Edie remembers the mail train","teller":"aunt","observers":["lou"],"t_page":1,"t_story":20}
:: letter [Event committed] {"summary":"Jack reads his letter to the guard","frame_id":"train","teller":"jack","observers":["guard"],"t_page":2,"t_story":8}
:: ask [Event committed] {"summary":"A boy asks for a father","frame_id":"letter","t_page":2,"t_story":1}
-->
“Jack used to try his letters out on the guard,” Aunt Edie said. “Listen to this one. ‘Dear Sir, last Christmas I asked for a father.’”

<!-- ikb
:: knock [Event committed] {"summary":"Lou answers the door","actors":["lou"],"t_page":3,"t_story":21}
-->
The doorbell rang. Lou signed for the parcel. “Go on, Auntie.”

<!-- ikb
:: post [Event committed] {"summary":"He sends the father back","frame_id":"letter","t_page":4,"t_story":2}
-->
“‘This year I enclose him. Please send the bicycle instead.’”

Run `ikb slice tales` for the two audiences, then `ikb slice tales letter` for the two pieces.

<!-- expect
{
  "checks": [
    {
      "args": ["slice","tales","--json"],
      "assertions": [
        {"path":"order","eq":["train","letter"]},
        {"path":"notes.letter.inside","eq":"train"},
        {"path":"notes.train.heard_by","eq":["lou"]},
        {"path":"notes.letter.heard_by","eq":["guard"]}
      ]
    },
    {
      "args": ["slice","tales","letter","--json"],
      "assertions": [
        {"path":"order","eq":["letter","ask","post"]},
        {"path":"notes.ask.page","eq":2},
        {"path":"notes.post.page","eq":4},
        {"raw_not_contains":"knock"}
      ]
    },
    {
      "args": ["slice","without","aunt","--json"],
      "assertions": [
        {"path":"notes.post.status","eq":"falls"}
      ]
    }
  ]
}
-->
