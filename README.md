# Portable

Your memory, shared by every AI app you use. Portable runs on your computer and
gives any MCP client the same encrypted memory, so what you tell one agent the
others know too.

Early development: expect breaking changes.

## Try it

Building needs [mise](https://mise.jdx.dev), which installs the right Rust, plus a C compiler,
`make` and Perl.

```sh
mise install
mise run build
./target/release/portable serve              # leave running
./target/release/portable client add "Codex" # prints a token and setup commands
```

For apps that ignore MCP server instructions, add this to their personal instructions:

> At the start of each conversation, call Portable's `memory_open`. Save anything worth
> remembering.

## How it fits together

- `crates/core` is the engine: the encrypted store and `ops.rs`, where every operation is
  defined once with its input, permission and description.
- `crates/portable` is the binary. MCP (`/mcp`), the HTTP API (`/api/v1`, unstable) and the
  CLI are thin adapters over those operations. To add a feature, add an operation.

Every change to a memory adds a revision, so edits and deletions can be undone. Changing a
memory requires the revision you read, so two agents can't silently overwrite each other.

## Security

- The database, including its search index, is encrypted with SQLCipher. The key is in the OS
  keychain, or set `PORTABLE_PASSPHRASE` on machines without one.
- The server listens on 127.0.0.1 only, needs a token for every request, and refuses
  browsers. Each app has its own token, which you can revoke.
- This does not protect against malware running as you. Tokens you put in an app's config
  are only as private as that file.
- Deleting a memory hides it but keeps its history. There is no permanent erase yet.

`PORTABLE_HOME` changes where data is kept.

## Development

```sh
mise run serve          # run from source
mise run check          # lint and test; run before committing
mise run test:keychain  # uses the real OS keychain
```

`mise tasks` lists the rest.
