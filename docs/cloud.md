# Portable Cloud: design

A plan, not a promise. Step 2 is partly built; the rest isn't started.

## What it is for

Portable works without it. The cloud adds what one computer can't do alone:

| Step | What people get | Can our server read their data? |
|---|---|---|
| 1. Sign-in | Google, GitHub, Slack and others without making your own app | Sign-in tokens, in passing, for services that require a secret |
| 2. Sync | The same memories on all your computers | No |
| 3. Private forwarding | Portable in the Claude app, on your phone and on the web, while a computer of yours is on | No |
| 4. Backup and hosted sync | Computers needn't be on together; recovery if you lose them | No |
| 5. Always on | Step 3 with every computer off | Only while answering a request |

Private is the default. Always on is a choice, and says what it changes.

## Shape

- **The app** (this repo, Apache-2.0) has everything that runs on the user's computer, including
  sync and the computer's end of forwarding.
- **The server** (its own repo, FSL-1.1-ALv2, so each version becomes Apache-2.0 after two years)
  is one program, in Rust like the app. The same program runs ours and everyone else's.

Self-hosting: run the server, then give Portable its address under "Use my own server", which also
links to the repo and its setup steps. It starts with one person, who can invite others. It does not
include our registrations with Google, Slack and so on: a self-hosted server can use our sign-in
service, or its owner's registrations.

## 1. Sign-in

Three kinds of service, from least to most involvement:

- **No server involved.** GitHub's device flow needs only a public ID. Google's desktop apps are
  issued a secret that isn't expected to stay secret. Portable talks to them directly.
- **Registering by itself.** Most services let Portable register when someone signs in, and each
  sign-in gets its own ID (built). The new MCP standard prefers one public ID page for all copies of an
  app. We decided against it: whoever took over our domain could pose as Portable everywhere, and any
  program on the computer could reuse an approval. Every service that reads such pages also lets apps
  register. If one that people want stops, revisit it for that one only.
- **A secret we hold.** Asana, HubSpot and Slack. Portable sends the sign-in code to our server,
  which adds the secret, passes it on, and returns the tokens. It stores and logs neither. Renewing
  a sign-in goes the same way, so these services stop working if our server is down for long.

Reading Gmail or Drive for the public needs verification by Google and a security assessment every
year. Making your own app stays available.

## 2. Sync

**Connecting.** [iroh](https://github.com/n0-computer/iroh) connects each computer to another by its
key, directly where possible. Two small services help, both open source, and part of our server:

- *Lookup*: where to find the computer with this key.
- *Relay*, for when a direct connection is impossible. iroh says about 9 in 10 network conditions
  allow a direct one. The relay passes on encrypted data that it can't read.

They see which computers connect, their network addresses, when, and how much is sent. Portable uses
iroh's public ones for now. Those are for development only, so we run our own before a release.

**Keeping the relay small.** Every computer that syncs stays in touch with a relay, even if its data
goes directly, so what counts is how many there are more than how much they send. So:

- a computer with no others never contacts one (built);
- only memories go through it, not files or forwarding, which have their own limits;
- the relay limits how much each computer sends, and only sync slows down when it is reached;
- a release gets its relay's address from us, so it can move, be split up or be limited without an update;
- anyone can run their own.

**Adding a computer (built).** One shows a code; you enter it on the other. Both work out a temporary
key from the code, which is how they find each other. 60 random bits, ten minutes, one use. Any
computer can remove another. A removed one gets nothing new but keeps what it has.

**What syncs**

| | |
|---|---|
| Memories, with history, deletions and erasures | Yes (built) |
| Tool servers on the web, with keys and sign-ins | Yes (built) |
| Tool servers that are programs | No. They may not be installed there |
| Connected apps, activity log, AI choices | No. They belong to one computer |

**If both changed a memory while apart (built):**

- the later change becomes current, and the other stays in its history;
- dreaming is given both, to combine them or ask;
- a change beats a deletion, the user's or an app's words beat dreaming's, and an erasure beats
  everything.

**Sign-ins (built).** Many services accept each renewal of a sign-in only once, and may end it if they
see an old one again. So computers take turns: get the newest from the others, renew it, and pass it on
before the next turn. That can fail only if one renewed it, went off before the other came on, and the
other then needs it. It heals when the first is back, or by signing in once on either. Step 4 removes this too.

Computers take turns to dream, and tell each other what has been considered.

**Limit:** two computers sync only while both are on. Step 4 removes that.

## 3. Private forwarding

Each person gets an address, such as `name.example.com`, to add to Claude as a connector.

- The server reads only the name that a connection asks for, and passes the still-encrypted bytes
  to that person's computer over the link from step 2.
- The certificate's key is made on the computer and never leaves it, so encryption ends there.
- Portable does its own sign-in for these apps, and each new app is approved on the computer.
- Only MCP and that sign-in are reachable this way. The rest of Portable stays local.
- With several computers, it uses one that is on. With none, the app gets a clear message.

What this doesn't hide: the AI app sees what it asks for; we see when and how much. And as we'd own
the domain, we could in theory obtain another certificate and pose as the computer. Certificates are
publicly logged, so Portable can watch for one it didn't make.

## 4. Backup and hosted sync

The server becomes one more place that computers sync with, except that it holds only encrypted
revisions. The key is shared among the user's computers. Losing them all means needing a recovery
code, which we can't reset.

## 5. Always on

The server runs Portable for the user when no computer is on. Something must read a memory to answer
with it, so this can't be end-to-end encrypted. What we can do is not keep the key:

- The stored key is locked with the token that the AI app sends with each request. We keep only a
  fingerprint of the token.
- A request unlocks the key in memory, and it is forgotten afterwards.
- So a copy of our database is unreadable. Someone who controlled the running server could read what
  passes through while they did.

Dreaming can't run there, and neither can tool servers that are programs. Tool
sign-ins are renewed in turns with the user's computers, as in step 2.

## To prove before relying on it

1. **Claude works through a forwarder that can't read the traffic**, including its sign-in. Step 3
   depends on it.
2. **Certificates at scale.** Issuers limit how many one domain may have each week. We may need an
   exemption or a second issuer.
3. **Always on's key scheme**, reviewed by someone who does this for a living, before any launch.
