# The speech

<!-- ikb
:: toast [Fact committed] {"text":"The chairman answers the speech with a single syllable."}
-->
After the forty-seven names, after the list of the departed, after the costly improvements to the roof, the chairman rose to reply. “No.”

## On the chairman

<!-- ikb
:: snub [Fact committed] {"text":"The timing makes the refusal funny."}
snub -depends_on-> toast ^reading [committed] {"props":{"ground":"He even stands up for it."}}
-->
A man may refuse a new roof from his seat. Our chairman rises, and for a moment we settle in for another forty-seven names.

---

Which line of the story is the essay reading?

<!-- expect
{"checks":[
  {"args":["slice","trace_back","snub","--json"],"assertions":[
    {"path":"order","contains":"toast"},{"raw_contains":"He even stands up for it."}]},
  {"args":["passage","28-toast.md:6","--json"],"assertions":[
    {"raw_contains":"snub"},{"raw_contains":"forty-seven names"}]}
]}
-->
