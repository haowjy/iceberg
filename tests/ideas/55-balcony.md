# A seat in the balcony

<!-- ikb
:: ada [Char committed] {"name":"Ada","blind_spots":["PRIVATE"],"motive":"PRIVATE","wound":"PRIVATE"}
:: ned [Char committed] {"name":"Ned"}
:: box [Place committed] {"name":"Box","description":"PRIVATE"}
:: bar [Place committed] {"name":"Bar"}
:: pit [Place committed] {"name":"Pit"}
:: bow [Object committed] {"name":"Bow"}
:: fee [Constraint committed] {"name":"Late fee","statement":"Pay double","rigor":"opaque","visibility":"secret"}
:: ban [Constraint committed] {"name":"Bar rule","statement":"No smoking","visibility":"common","exception_or_dissent":"PRIVATE"}
:: pass [Constraint committed] {"name":"PRIVATE","statement":"Staff enter free"}
:: walk [Event committed] {"summary":"Ada leaves the bar","actors":["ada"],"location_id":"bar","t_page":1}
:: wait [Event committed] {"summary":"Ada takes her seat","actors":["ada"],"location_id":"box","t_page":2}
:: question [Thread committed] {"setup_event_id":"wait","summary":"PRIVATE"}
box -connected_to-> bar ^exit [committed] {}
box -sightline_to-> bar ^view [committed] {}
pit -sound_bleeds_to-> box ^duct [committed] {}
ned -holds-> bow ^grip [committed] {"valid_from_page":1}
ned -located_at-> pit ^seat [committed] {"valid_from_page":1}
:: tap [Event committed] {"summary":"Ned taps the rail","location_id":"pit","actors":["ned"],"t_page":3}
delivery(ada, sensory_clue) ^taps [committed] {"event_id":"tap","summary":"Two taps"}
:: tune [Event committed] {"summary":"Ned tunes up","location_id":"pit","actors":["ned"],"t_page":4}
delivery(ada, sensory_clue) ^note [committed] {"event_id":"tune","summary":"A thin high note from below"}
delivery(ada, initial_fact) ^bill [committed] {"fact_id":"fee","summary":"A surcharge","valid_from_page":5}
believes(ada, fee, knows_true) ^learn [committed] {"acquisition":"initial","delivery_id":"^bill"}
:: smoke [Event committed] {"summary":"Ned lights a cigarette","location_id":"bar","actors":["ned"],"t_page":7}
delivery(ada, visual_action) ^glass [committed] {"event_id":"smoke","summary":"She sees him through the glass"}
reader_knows(fee, 6, reliable) ^print [committed] {}
-->
She put her ear to the brass grille.

<!-- expect
{"checks":[
  {"args":["pov","ned","--page","3","--json"],"assertions":[{"raw_not_contains":"Ada"},{"raw_contains":"Bow"}]},
  {"args":["pov","ada","--page","1","--json"],"assertions":[{"path":"snapshot.nodes.box","absent":true}]},
  {"args":["pov","ada","--page","4","--json"],"assertions":[
    {"raw_contains":"Two taps"},{"raw_contains":"thin high note"},{"raw_contains":"No smoking"},
    {"raw_contains":"^exit"},{"raw_contains":"^view"},{"raw_not_contains":"PRIVATE"},
    {"raw_not_contains":"Pay double"},{"raw_not_contains":"Ned"},{"raw_not_contains":"Bow"},{"raw_not_contains":"Pit"},{"raw_not_contains":"tune"}
  ]},
  {"args":["pov","ada","--page","5","--json"],"assertions":[{"raw_contains":"Pay double"}]},
  {"args":["pov","ada","--page","7","--json"],"assertions":[{"raw_contains":"Ned lights a cigarette"},{"raw_contains":"^glass"}]},
  {"args":["pov","ned","--page","7","--json"],"assertions":[{"raw_contains":"smoke"},{"raw_not_contains":"Ada"},{"raw_not_contains":"^glass"}]},
  {"args":["slice","what_knows","ada","--page","4","--json"],"assertions":[{"raw_not_contains":"PRIVATE"},{"raw_not_contains":"Ned"}]},
  {"args":["find","double","--mode","reader","--page","5","--json"],"assertions":[{"raw_not_contains":"fee"}]},
  {"args":["find","double","--mode","reader","--page","6","--json"],"assertions":[{"raw_contains":"fee"}]}
]}
-->
