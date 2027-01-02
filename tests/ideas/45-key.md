# The late shift

<!-- ikb
:: now [Event committed] {"summary":"Jo orders a new sign","t_page":1,"t_story":3}
:: key [Event committed] {"summary":"Jo gets the key","t_page":2,"t_story":2}
-->
Jo ordered a CLOSED sign in gilt. She had won the key to the shop that morning and her first act as proprietor would be to take the day off.

Run `ikb slice questions`.

<!-- expect
{
  "checks": [
    {
      "args": ["slice","questions","--json"],
      "assertions": [
        {"path":"order","eq":["key"]},
        {"path":"notes.key","eq":{"kind":"surprise","page":2}}
      ]
    }
  ]
}
-->
