# The registrar

<!-- ikb
:: clerk [Voice committed] {"name":"The registrar"}
:: rule [Constraint committed] {"name":"No hedging","layer":"style","statement":"The registrar never hedges."}
clerk -bound_by-> rule ^voice [committed] {"props":{"ground":"Perhaps belongs to the widow."}}
-->
He signed the register at four. He left by the side door. His wife stood in the rain till six.

“Perhaps he went for the car,” she said.

<!-- ikb
clerk -violates-> rule ^once [committed] {"props":{"ground":"For one line he lends her his authority."}}
-->
Perhaps he did.

---

Where does the registrar take up the widow’s word?

<!-- expect
{"checks":[
  {"args":["slice","relations","clerk","--json"],"assertions":[
    {"raw_contains":"clerk -bound_by-> rule"},{"raw_contains":"Perhaps belongs to the widow."},
    {"raw_contains":"clerk -violates-> rule"},{"raw_contains":"For one line he lends her his authority."}]},
  {"args":["passage","30-perhaps.md:15","--json"],"assertions":[
    {"raw_contains":"^once"},{"raw_contains":"Perhaps he did."}]}
]}
-->
