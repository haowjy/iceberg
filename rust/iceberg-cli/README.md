# meridian-iceberg-cli

`ikb` finds what contradicts what in a long story. The story's facts are lines of text in `.ikb` files beside the
manuscript, which you or an agent edit; `ikb` checks them, shows what one character may know at a point in the story,
and lists what to reread after a change. Part of [Meridian Iceberg](https://github.com/haowjy/iceberg).

It is one native program, with no runtime to install. It is also installed under the name `iceberg`.

```bash
cargo install meridian-iceberg-cli
```

```bash
printf 'pack = "fiction"\n' > iceberg.toml
cat > world.ikb <<'IKB'
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: f:poison [Fact committed] {"text":"Bo poisoned the wine","visibility":"secret"}
believes(c:ann, f:poison, knows_true) ^knows [committed] {"acquisition":"told_by"}
IKB
ikb check                  # an error: nobody told Ann
ikb pov c:bo --format md   # what Bo may know, to paste into a prompt
```

`ikb skill show` prints the guide; `ikb skill show schema [KIND]` and `ikb skill show errors [CODE|RULE]` print either the full reference or one targeted section.

## For agents

`ikb mcp` is a read-only [MCP](https://modelcontextprotocol.io) server on stdio. `--profile pov-read` serves one view,
fixed when it starts, for an agent that must not learn what its character does not know:

```bash
ikb mcp --root my-novel --profile pov-read --lock-mode pov --lock-pov c:ann --lock-page 12
```

Its callers are not told that anything is hidden.

## Features

`loro` (on by default) reads `.loro` stores. Build with `--no-default-features` to leave it out; text projects need
nothing from it.

## License

Apache-2.0
