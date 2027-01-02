# The viola

<!-- ikb
:: ann [Char committed] {"name":"Ann"}
:: bo [Char committed] {"name":"Bo"}
:: jo [Char committed] {"name":"Jo"}
:: stage [Place committed] {"name":"Stage"}
:: tram [Place committed] {"name":"Night tram"}
:: shop [Place committed] {"name":"Pawnbroker"}
:: viola [Object committed] {"name":"Viola","unique":true}
:: bow [Event committed] {"summary":"The encore","actors":["ann"],"observers":["bo"],"location_id":"stage","t_page":1}
bo -holds-> viola ^solo [committed] {"valid_from_page":1}
:: ride [Event] {"summary":"Bo slips out","participants":["bo"],"location_id":"tram","t_page":2}
:: sale [Event] {"summary":"Jo buys the viola","actors":["jo","bo"],"mentions":["viola"],"location_id":"shop","t_page":3}
jo -holds-> viola ^sold {"valid_from_page":3}
-->
Ann went on clapping after the curtain came down.

<!-- expect
{"checks":[
  {"args":["slice","relations","viola","--json"],"assertions":[{"path":"notes.viola.located_at","eq":"shop"},{"raw_not_contains":"^solo"}]},
  {"args":["slice","relations","viola","--page","2","--json"],"assertions":[{"path":"notes.viola.located_at","eq":"tram"}]},
  {"args":["slice","relations","viola","--page","3","--json"],"assertions":[{"path":"notes.viola.located_at","eq":"shop"},{"path":"order","contains":"^sold"},{"raw_not_contains":"^solo"}]},
  {"args":["pov","bo","--page","3","--chars","jo","--json"],"assertions":[{"path":"packet.place_id","eq":"shop"}]},
  {"args":["pov","bo","--page","3","--canon-only","--json"],"assertions":[{"path":"snapshot.locations.bo","eq":"stage"},{"raw_not_contains":"shop"}]},
  {"args":["pov","ann","--page","3","--json"],"assertions":[{"path":"snapshot.locations.bo","eq":"stage"},{"path":"snapshot.locations.viola","eq":"stage"},{"raw_not_contains":"^sold"},{"raw_not_contains":"shop"},{"raw_not_contains":"tram"}]}
]}
-->
