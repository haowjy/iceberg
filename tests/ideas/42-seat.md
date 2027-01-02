# One seat

<!-- ikb
:: kit [Char committed] {"name":"Kit"}
:: jetty [Place committed] {"name":"Jetty"}
:: red [Image committed] {"name":"A red scrap"}
:: passage [Want committed] {"owner":"kit","text":"A seat on the launch"}
:: flood [Part committed] {"summary":"High water","from_page":1}
:: break [Event committed] {"summary":"The dyke goes","t_page":1,"actors":["kit"],"location_id":"jetty"}
:: safe [Thread committed] {"summary":"Will Kit get clear?","setup_event_id":"break"}
-->
Kit saw the dyke go from the end of the jetty. The cows went by first, swimming in a neat file.

<!-- ikb
:: list [Part committed] {"summary":"Evacuation","from_page":2}
:: ticket [Event committed] {"summary":"Kit gets a ticket","t_page":2,"actors":["kit"],"location_id":"jetty"}
ticket -caused_by-> break ^evacuate [committed] {}
ticket -grants-> passage ^seat [committed] {}
ticket -evokes-> red ^paper [committed] {}
-->
The ferryman came down the jetty with the flood list. He tore Kit a red ticket for the launch.

<!-- ikb
:: shore [Part committed] {"summary":"Left behind","from_page":3}
:: putout [Event committed] {"summary":"Kit is put ashore","t_page":3,"actors":["kit"],"location_id":"jetty"}
putout -costs-> passage ^lost [committed] {}
putout -caused_by-> ticket ^colour [committed] {}
putout -evokes-> red ^rag [committed] {}
-->
A deckhand took one look at the ticket and put Kit back on the jetty. A red rag hung from the chain across the steps.

<!-- ikb
:: dawn [Part committed] {"summary":"Breakfast","from_page":4}
:: tea [Event committed] {"summary":"Kit makes tea","t_page":4,"actors":["kit"]}
reader_knows(^colour, 4, reliable) ^key [committed] {}
-->
At first light Kit boiled tea in a paint tin. On the back of the ticket, in print so small she had to take off her glasses, it said *Red tickets good for cattle only*.

Run `ikb slice shape`. The same ticket gets her a seat and costs her one. We learn why over breakfast.

<!-- expect
{
  "checks": [
    {
      "args": ["slice","shape","--json"],
      "assertions": [
        {"path":"notes.list.join","eq":{"from":"flood","links":[{"kind":"because","edge":"^evacuate"}],"shared":{"people":["kit"],"places":["jetty"],"questions":["safe"]}}},
        {"path":"notes.shore.join","eq":{"from":"list","links":[{"kind":"why later","edge":"^colour","page":4},{"kind":"but","grants":"^seat","costs":"^lost","want":"passage"}],"shared":{"people":["kit"],"places":["jetty"],"questions":["safe"],"images":["red"],"wants":["passage"]}}},
        {"path":"notes.dawn.join.links","eq":[{"kind":"then"}]}
      ]
    }
  ]
}
-->
