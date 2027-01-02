# One-way glass

<!-- ikb
:: lin [Char committed] {"name":"Lin"}
:: pat [Char committed] {"name":"Pat"}
:: booth [Place committed] {"name":"Booth"}
:: stage [Place committed] {"name":"Stage"}
booth -connected_to-> stage ^door [committed] {"props":{"door":"closed"}}
booth -sightline_to-> stage ^glass [committed] {}
:: cue [Fact committed] {"text":"Wait for the cough","visibility":"secret"}
delivery(lin, initial_fact) ^memo [committed] {"fact_id":"cue","summary":"Wait for the cough."}
believes(lin, cue, knows_true) ^ready [committed] {"acquisition":"initial","delivery_id":"^memo"}
says(lin, cue, asserts) ^line [committed] {"words":"Wait for the cough."}
:: start [Event committed] {"actors":["lin","pat"],"summary":"They lift the curtain","t_page":6}
start -depends_on-> cue ^why [committed] {}
:: w [Want committed] {"owner":"pat","text":"A full house"}
-->
Pat took up the slack and waited for Lin to pull.

<!-- expect
{"checks":[
  {"args":["slice","sightlines","booth","--json"],"assertions":[{"path":"order","contains":"^glass"},{"path":"order","contains":"^door"}]},
  {"args":["slice","wants","--json"],"assertions":[{"path":"order","eq":["w"]}]},
  {"args":["slice","readiness","--page","1","--json"],"assertions":[{"path":"totals.not_ready","eq":0}]}
]}
-->
