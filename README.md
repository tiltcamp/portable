# Portable

Your memory and tools, shared by every AI app you use. Portable runs on your computer and
gives any MCP client the same encrypted memory, so what you tell one agent the
others know too. Add an MCP server to it once, and they can all use that as well.

Early development: expect breaking changes.

## Try it

Building needs [mise](https://mise.jdx.dev), which installs the right Rust and Node, plus a C
compiler. Linux and Windows also need Perl, and Linux needs `make`, to build OpenSSL.

```sh
mise install
mise run build
./target/release/portable install            # run in the background from now on
./target/release/portable open               # view memories and connect apps
```

“Connect all”, on the first page, sets up Claude Code, Claude Desktop and Codex. The Apps page and
`portable app connect` can also do just one. This edits those apps' own settings files, and
disconnecting undoes it.

There is also a desktop app, with a window and a menu bar icon, that installs and upgrades the
background service for you. `mise run app` builds it into `target/release/bundle`. Removing it on
macOS or Linux leaves the service running; run `portable uninstall` first to stop that too.

The desktop app checks GitHub once a day for a new version and offers to install it; its icon's
menu can make that automatic, or stop the checks. Without the desktop app, upgrade by running
`portable install` from a newer download. If a new version fails to start, the program and
memories you had before are put back.

Apps connect over HTTP. For those that can only launch a program, such as Claude Desktop,
`portable connect` passes messages to the server; “Connect another app” on the Apps page has the settings.

For apps that ignore MCP server instructions, add this to their personal instructions:

> At the start of each conversation, call Portable's `memory_open`. Save what I ask you to,
> and anything clearly worth keeping.

`portable install` needs no admin rights. It copies the program into its data directory and
starts it at login; run it again from a newer build to upgrade. `portable uninstall` reverses
it and keeps your memories. To run it by hand instead, use `portable serve`.

### Dreaming

Memories pile up: duplicates, clutter, notes that disagree. About once a day, when enough has changed
and your apps are quiet, Portable has an AI you already use tidy them. It joins duplicates, removes clutter, makes
memories easier to find, and asks you about anything only you can settle. Each change comes with a
reason and can be undone. You can also ask any connected app to "tidy my memory".

This is on from the start if you have Claude Code or Codex, and your memories are sent to the one that
does it. Turn it off on the Dreaming page, or remove an app under Settings to never use that one.

### Several computers

Under Settings, choose "Show a code" on one computer and "Enter a code" on another, or use
`portable sync invite` and `portable sync join CODE`. From then on they have the same memories and
tools, and so do any others you add. They connect straight to each other where they can, so both have to be on at
some point. You stay signed in to your tools on each of them. Tools that are programs, and connected
apps, stay on the computer you added them to.

If you change a memory on two computers before they sync, the later change counts, the other stays in the memory's
history, and dreaming sees both. Erasing a memory erases it on all of them.

### Tools

The Tools page lists well-known services to add, each run by the company itself. For any other, there or
with `portable tool add`, paste a web address, a command or the JSON that a
tool server's instructions give you. Every connected app then gets its tools through Portable, except
those limited to reading memory. Switch off any server or single tool for all apps at once. Portable
also finds servers already set up in Claude Code, Claude Desktop and Codex, and can copy them.

If a server wants you to sign in, Portable gives you a link for that and keeps you signed in. Some only let
in apps they know. For Google, Asana, Box and HubSpot, the Tools page shows how to make an app there that is
just for you; for Google, one does for Gmail, Drive, Calendar, Docs and the rest. GitHub takes an API key.

Portable uses the version of Google's servers that leaves out what Google wants approved each time, such as
sending mail, sharing files and deleting events.

The Tools page and `portable tool activity` show which app used which tool in the last 30 days, and
whether it worked. Apart from error messages, what was sent or came back isn't kept.

Apps see changes in new conversations. Servers that use the old SSE connection don't work.

### AIs that Portable may use

Settings shows which AI apps you have, your plan with each and how much of it is left. Portable
uses Claude Code and Codex if you have them, which count towards your plan. You can add Ollama and LM
Studio, which stay on your computer, and services you have a key for. With several, it uses the plan
with the most left, or the first available if you prefer, and moves on if one fails. What it does by
itself leaves the last 20% of your plans for you, and never uses an app that won't say what is left.

## How it fits together

- `crates/portable` is the program. Everything it can do is an operation (`operation.rs`), defined
  once with its input, permission and description by the feature it belongs to: `memory`, `dream`,
  `tools` (other MCP servers), `sync` (your other computers), `apps` (the AI apps that use Portable) and `ai` (the AIs that Portable uses).
- MCP (`/mcp`), the HTTP API (`/api/v1`, unstable) and the CLI are thin layers over those operations.
  To add a feature, add a module and list its operations in `operation.rs`.
- Features share the encrypted database (`store`), access control (`access.rs`) and a way to run
  other programs (`programs.rs`).
- `crates/desktop` is the desktop app (Tauri): a window around the same web UI. It bundles the
  `portable` program and drives it, so the background service is the same with or without it.
- `ui` is the web UI (Svelte), embedded in the binary. It only talks to the HTTP API.
- `sites/home` is useportable.app, and `sites/id` is id.useportable.app, whose `client.json` tells
  services who Portable is. They know it by that address, so it can never move. `mise run sites:publish`
  publishes both.

`tools` passes requests on to other MCP servers. It remembers what each offers, so listing tools
never waits for one, connects when a tool is first used, shares that connection between apps, and
closes it after half an hour without use. Tools are named `server__tool`. A call is never repeated,
as it may already have done something. A server without a built-in logo is shown with the icon it or its
website provides, fetched once when it connects and then kept.

`sync` keeps computers level. Each has a log of what others may lack: revisions, erasures, what dreaming
has considered, tool servers, and which computers there are. They ask each other for whatever comes after the last
number they saw. [iroh](https://github.com/n0-computer/iroh) connects them by their keys. If two change a
memory at once, it has two branches, and `memory/storage.rs` picks the same one everywhere.
Many services accept each renewal of a sign-in only once, so computers take turns to renew one
(`CredentialStore` in `tools/sign_in.rs`). A tool server that is a program is never shared, since that
would let one computer decide what runs on another. Still to come, and planned in [docs/cloud.md](docs/cloud.md): our own lookup and relay servers. Until
then it uses iroh's public ones, which are for development only.

Two parts are for when Portable itself needs an AI:

- `ai` picks one the user has chosen and asks it for JSON of a given shape. AI apps
  are run without a window; services and local models go through
  [genai](https://github.com/jeremychone/rust-genai). To support another, add an entry to a list
  there. An app must be able to run without tools and without saving the conversation.
- `dream/plan.rs` decides what an AI is shown and what it may change. An AI only ever
  proposes changes. Portable refuses any that would drop exact details, overwrite something newer
  or change the user's own words.

Every change to a memory adds a revision, so edits and deletions can be undone. Changing a
memory requires the revision you read, so two agents can't silently overwrite each other.

## Security

- The database, including its search index, is encrypted with SQLCipher. The key is in the OS
  keychain, or on machines without one, use `PORTABLE_PASSPHRASE` or
  `--passphrase-file`. A passphrase file is only as private as where you keep it.
- The server listens on 127.0.0.1 only, needs a token for every request, and refuses
  other websites. Each app has its own token, which you can revoke.
- On a computer you share, someone else with an account could use Portable's port while it isn't
  running, and be sent an app's token.
- This does not protect against malware running as you. Tokens you put in an app's config
  are only as private as that file.
- `portable open` signs your browser in with a single-use link. Sessions end when the server
  stops.
- Syncing is off until you add another computer. What computers send each other is encrypted from one to the
  other. The servers that help them connect can't read it, but see their network addresses, and when and
  how much they send. A code to join lasts ten minutes and works once. A computer you remove gets
  nothing new, but keeps what it has, including your sign-ins to tools. If it was lost or stolen, also
  sign Portable out on each service's own website.
- Memories are written by AI, so the web UI treats their text as untrusted: no HTML, no
  images, no connections to other sites.
- Dreaming sends your memories to an AI app on this computer, and so to the company behind it, unless
  you turn it off. It treats memories as untrusted too: the AI it runs gets no tools and keeps no transcript.
  Service keys are kept in the encrypted database.
- A tool server you add runs as you, or gets whatever an app sends it, so add only ones you trust.
  Only you can add one; apps can't. Its keys, and what it gives Portable when you sign in, are kept in the encrypted database and never shown again.
  What a server says reaches your apps unchecked, as it would without Portable.
- The desktop app installs only updates signed with our own key, and the signature covers the
  version, so an old release can't pose as a new one. Checking sends nothing about you beyond
  what any download reveals.
- Deleting a memory hides it but keeps its history. Erasing it destroys every version, though
  not copies in backups you made.

`PORTABLE_HOME` changes where data is kept.

## Development

```sh
mise run dev            # a separate copy with sample data, which reloads as you edit
mise run dev:app        # the same copy in the desktop app
mise run dev:cli ...    # run a `portable` command against it
mise run check          # lint and test; run before committing
mise run app:lint       # check the desktop app's code
mise run app            # build the desktop app and its installer
mise run evals          # see how well real AI apps use memory; uses your own plans
mise run test:keychain  # uses the real OS keychain
mise run test:service   # installs and removes a real background service
```

The copy keeps its data in `.dev`; delete that folder to start over. [AGENTS.md](AGENTS.md) has the
working agreement, for people as much as for AI agents.

`mise tasks` lists the rest.

### Releasing

1. Set `version` in `Cargo.toml`, run `mise run build` to update `Cargo.lock`, and commit.
2. Push a matching tag, such as `v0.1.0`. GitHub builds, signs and tries out every download, then
   drafts a release.
3. Check the draft and publish it. Publishing is what offers it to everyone's desktop app.

To rehearse, run the Release workflow by hand, on every system or just one; it stops before the
draft. Only changes to packaging, signing or updating need it. To check that a download
was built here, run `gh attestation verify <file> --repo useportable/portable`.

Signing reads these secrets from the `release` environment:

| Secret | Value |
| --- | --- |
| `APPLE_CERTIFICATE` | "Developer ID Application" certificate and key: a `.p12` file, base64-encoded |
| `APPLE_CERTIFICATE_PASSWORD` | The password of that `.p12` file |
| `APPLE_API_KEY` | App Store Connect team API key: the text of the `.p8` file |
| `APPLE_API_KEY_ID` | Its key ID |
| `APPLE_API_ISSUER` | Its issuer ID |
| `TAURI_SIGNING_PRIVATE_KEY` | Signs updates. Installed copies trust only this key, so never lose or replace it |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Its password |

## License

[Apache 2.0](LICENSE). Contributions are accepted under the same license. It covers the code,
not the Portable name or logo. Other logos belong to their owners, and only show which app is which.
