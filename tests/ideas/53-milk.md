# Sunday money

<!-- ikb
:: jo [Char committed] {"name":"Jo"}
:: meg [Char committed] {"name":"Meg"}
:: vic [Char committed] {"name":"Vic"}
:: tale [Event committed] {"summary":"Jo tells the children how she paid the milkman","teller":"jo","observers":["meg","vic"],"t_page":3,"t_story":80}
:: tin [Fact committed] {"text":"The money came from the collection tin","visibility":"secret","frame_id":"tale"}
:: later [Fact committed] {"text":"The vicar paid it back","frame_id":"tale"}
says(jo, tin, asserts) ^aside [committed] {"event_id":"tale","t_page":7,"words":"Out of the collection tin.","private":true,"to":["meg"]}
believes(meg, tin, knows_true) ^learn [committed] {"delivery_id":"^aside","acquisition":"told_by"}
-->
Jo did the milkman's knock on the table. Vic went to the door.

“Where did you get sixpence?” Meg whispered.

“Out of the collection tin.”

<!-- expect
{"checks":[
  {"args":["pov","meg","--page","6","--json"],"assertions":[{"raw_not_contains":"collection tin"},{"raw_not_contains":"vicar"}]},
  {"args":["pov","vic","--page","7","--json"],"assertions":[{"raw_not_contains":"collection tin"},{"raw_not_contains":"^aside"},{"raw_not_contains":"vicar"}]},
  {"args":["pov","meg","--page","7","--json"],"assertions":[
    {"path":"snapshot.sayings.^aside.target","eq":"tin"},
    {"path":"snapshot.nodes.tin.frame_id","eq":"tale"},
    {"path":"snapshot.beliefs.^learn.delivery_id","eq":"^aside"},
    {"raw_not_contains":"vicar"}
  ]}
]}
-->
