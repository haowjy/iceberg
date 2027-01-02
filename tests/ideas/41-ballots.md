# Ward four

<!-- ikb
:: log [Fact committed] {"text":"Nine ballots issued"}
:: tally [Fact committed] {"text":"Ten ballots returned"}
:: par:audit [Parallel committed] {"sides":["log","tally"],"match":"changed","ground":"Every voter returned one paper. The box holds one extra."}
-->
We issued nine ballot papers. Each voter folded a paper once and slipped it through the slot. When we emptied the box we found nine folded papers and one flat one.

---

Which finding should agree with the issue log?

<!-- expect
{"checks":[
  {"args":["slice","parallels","log","--json"],"assertions":[
    {"path":"order","eq":["log","par:audit","tally"]},
    {"raw_contains":"The box holds one extra."}]}
]}
-->
