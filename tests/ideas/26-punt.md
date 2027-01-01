# The punt

<!-- ikb
:: punt [Fact committed] {"text":"Only Kit and Tom have punts."}
:: hand [Fact committed] {"text":"The pole was in the left hand. Tom has no left hand."}
-->
Two punts on this reach, Kit’s and her brother’s. The boy had seen the pole go down to port, the left hand on top. Tom had lost his at Dunkirk.

<!-- ikb
:: call [Fact committed] {"text":"Kit gave her name on the wireless."}
:: kit [Fact committed] {"text":"Kit made the crossing."}
kit -depends_on-> punt ^pair [committed] {"props":{"and":["hand"]}}
kit -depends_on-> call ^alone [committed] {}
-->
“Kit here. I’m across. Send the van.”

---

If I cut the boy, what still identifies Kit? If I cut the call, which clues have to go together?

<!-- expect
{"checks":[
  {"args":["slice","without","hand","--json"],"assertions":[
    {"path":"notes.kit.status","eq":"shaken"},
    {"path":"notes.kit.lost.depends_on","eq":["hand"]},
    {"path":"notes.kit.remaining","eq":["call"]},
    {"path":"order","contains":"^pair"},
    {"path":"order","contains":"^alone"}]},
  {"args":["slice","without","call","--json"],"assertions":[
    {"path":"notes.kit.remaining","eq":["hand","punt"]},
    {"path":"order","contains":"^pair"}]},
  {"args":["slice","trace_forward","hand","--json"],"assertions":[
    {"path":"order","contains":"kit"}]}
]}
-->
