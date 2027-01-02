# Left luggage

<!-- ikb
:: ivy [Char committed] {"name":"Ivy"}
:: ron [Char committed] {"name":"Ron"}
:: ma [Char committed] {"name":"Ma"}
:: hall [Place committed] {"name":"Booking hall"}
:: shed [Place committed] {"name":"Parcel shed"}
:: case [Object committed] {"name":"Ma's suitcase"}
:: noon [Event committed] {"summary":"Ron says Ma took the noon train","actors":["ron","ivy"],"mentions":["ma"],"location_id":"hall","t_story":1,"t_page":1}
ron -holds-> case ^carry [committed] {"valid_from_story":1,"valid_until_story":4,"valid_from_page":1,"valid_until_page":4}
ron -relates_to-> ivy ^pity [committed] {"valid_from_story":1,"valid_from_page":1,"props":{"frame":"pities her"}}
ivy -relates_to-> ron ^trust [committed] {"valid_from_story":1,"valid_from_page":1,"props":{"trust":2}}
hall -connected_to-> shed ^door [committed] {"props":{"public":true},"valid_from_story":1,"valid_from_page":1}
ron -located_at-> shed ^gone [committed] {"valid_from_story":2,"valid_from_page":2}
-->
“Ma took the noon train,” Ron said. He had her suitcase by the string. Ivy was still at the window counting out the fare when he slipped into the parcel shed.

<!-- expect
{"checks":[
  {"args":["pov","ivy","--page","2","--story","2","--json"],"assertions":[
    {"path":"snapshot.nodes.noon.mentions","eq":["ma"]},
    {"path":"snapshot.nodes.ma.name","eq":"Ma"},
    {"path":"snapshot.edges.^carry.dst","eq":"case"},
    {"path":"snapshot.edges.^trust.props.trust","eq":2},
    {"path":"snapshot.edges.^door.dst","eq":"shed"},
    {"path":"snapshot.edges.^carry.valid_until_story","eq":null},
    {"path":"snapshot.edges.^carry.valid_until_page","eq":null},
    {"raw_not_contains":"^pity"},{"raw_not_contains":"^gone"}
  ]},
  {"args":["recall","^pity","--mode","reader","--page","1","--json"],"assertions":[{"raw_contains":"pities her"}]}
]}
-->
