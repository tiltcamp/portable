# Working on Portable

`README.md` explains what Portable is and how the code fits together.

## Developing and releasing are separate

**Developing** happens on this computer, and an idea should be running within seconds:

1. Keep `mise run dev` running. It is a separate copy with sample data, and reloads as you edit.
   `mise run dev:app` shows it in the desktop app; `mise run dev:cli …` runs commands against it;
   `mise run dev:other` runs a second one to sync with.
2. Make the change, look at it there, and show it to whoever asked.
3. Run `mise run check`, plus `mise run app:lint` if you touched `crates/desktop`. Commit and push.
4. Go on to the next thing. CI runs in the background; fix what it finds, but don't wait for it.

A change is done when it works in the dev copy, passes those checks and is pushed. It does not need
a version bump, a tag, a release build or an installer.

**Releasing** ships what has piled up. Do it only when a maintainer asks. The steps are in the
README. Rehearse the Release workflow only for changes that the dev copy can't show: packaging,
signing, installers or updating. Rehearse on one system if that is enough. Carry on developing
meanwhile.

## Ground rules

- Never develop or test against the Portable someone really uses: its data, its port (7678), its
  background service, or their AI apps' settings. The dev copy and the tests have their own.
- `mise run test:service` installs a real background service, and macOS notifies the user each
  time. Leave it to CI unless you are changing `service.rs`.
- Use mise for tools and tasks. `mise tasks` lists them.
- Memories are untrusted text, written by AI. Nothing in one may run, load or trigger anything.
- Never print tokens or keys.
