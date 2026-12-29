<script lang="ts">
  import { untrack } from "svelte";
  import { Action } from "../lib/action.svelte";
  import { api, type KnownServer, type ToolServer } from "../lib/api.svelte";
  import OwnApp from "./OwnApp.svelte";
  import { GUIDES } from "./ownApps";
  import Trouble from "./Trouble.svelte";

  let { known, back, done, close }: {
    /** One that only needs a key, or an app made for it. */
    known?: KnownServer;
    /** Portable's address for coming back from signing in. */
    back: string;
    done: (server: ToolServer) => unknown;
    close: () => void;
  } = $props();

  let what = $state(untrack(() => known?.url ?? ""));
  let name = $state(untrack(() => known?.name ?? ""));
  let key = $state("");
  let variables = $state("");
  let id = $state("");
  let secret = $state("");
  const action = new Action();
  const guide = $derived(known?.app ? GUIDES[known.app] : undefined);

  const web = $derived(/^\s*https?:\/\//i.test(what));
  // Anything else that is pasted comes with its keys in it.
  const command = $derived(!!what.trim() && !web && !/^\s*(\{|"[^"]*"\s*:)/.test(what));

  function keys(): Record<string, string> {
    // Most want it like this. One that includes its own first word is left alone.
    if (web && key.trim()) return { Authorization: key.trim().includes(" ") ? key.trim() : `Bearer ${key.trim()}` };
    if (!command) return {};
    const lines = variables.split("\n").map((l) => l.trim()).filter(Boolean);
    return Object.fromEntries(lines.map((line) => {
      const at = line.indexOf("=");
      if (at < 1) throw new Error("Write each key as NAME=value, on its own line.");
      return [line.slice(0, at).trim(), line.slice(at + 1).trim()];
    }));
  }

  function add(event: Event) {
    event.preventDefault();
    return action.run(async () => done(await api.addTools(what, name, keys(), web && id.trim() ? { client_id: id, client_secret: secret } : undefined)));
  }
</script>

<h2>Add {known?.name ?? "a tool server"}</h2>
<form onsubmit={add}>
  {#if known && guide}
    <p class="muted">{known.app === "google" ? "Google" : known.name} only lets in apps it knows, so you make one there that is just for you. It takes a few minutes, and costs nothing.</p>
    <OwnApp {guide} {back} bind:id bind:secret />
  {:else if known}
    <p class="muted">{known.name} doesn't let people sign in from Portable yet, so it needs a key. <a href={known.key_page} target="_blank" rel="noopener noreferrer">Create one on its website</a>, then paste it here. Your apps can do whatever the key allows.</p>
    <label class="field">
      <span>API key</span>
      <!-- svelte-ignore a11y_autofocus: they just asked for this -->
      <input type="password" bind:value={key} required autofocus autocomplete="off" />
    </label>
  {:else}
  <label class="field">
    <span>Address, command or settings</span>
    <!-- svelte-ignore a11y_autofocus: they just asked for this -->
    <textarea bind:value={what} rows="4" required autofocus spellcheck="false" autocapitalize="off" aria-describedby="what-hint"
      placeholder={"https://example.com/mcp\nor\nnpx -y some-mcp-server"}></textarea>
    <span id="what-hint" class="small muted">Paste what its instructions give you. JSON for an app's settings works too.</span>
  </label>
  {#if web}
    <label class="field">
      <span>API key</span>
      <input type="password" bind:value={key} autocomplete="off" aria-describedby="key-hint" />
      <span id="key-hint" class="small muted">Most don't need one: if you have to sign in, that comes next.</span>
    </label>
    <details>
      <summary>It gave me a client ID</summary>
      <div class="more">
        <p class="small muted">Some services only let in apps they know. If you made one there for Portable, put its details here.</p>
        <OwnApp {back} bind:id bind:secret />
      </div>
    </details>
  {:else if command}
    <label class="field">
      <span>Keys</span>
      <textarea bind:value={variables} rows="2" spellcheck="false" autocapitalize="off" placeholder="API_KEY=value" aria-describedby="keys-hint"></textarea>
      <span id="keys-hint" class="small muted">If it needs any, one per line. Its instructions may call them environment variables.</span>
    </label>
  {/if}
  <label class="field">
    <span>Name</span>
    <input bind:value={name} maxlength="60" placeholder="Leave empty to have Portable pick one" />
  </label>
  {/if}
  <p class="small muted">
    {known ? "" : web ? "Your apps can send it whatever they are working on, so add only servers you trust."
      : "This runs a program on your computer, so add only servers you trust."}
    Keys are kept in Portable's encrypted database.
  </p>
  {#if action.error}<Trouble text={action.error} />{/if}
  <div class="row">
    <button class="primary" disabled={action.busy}>{action.busy ? "Connecting…" : "Add"}</button>
    <button type="button" onclick={close}>Cancel</button>
    {#if action.busy && !web}<span class="small muted" role="status">The first time can take a minute, as it may have to be downloaded.</span>{/if}
  </div>
</form>

<style>
  form { display: grid; gap: 16px; }
  .more { display: grid; gap: 16px; margin-top: 12px; }
  textarea { font-family: var(--mono); font-size: 13px; resize: vertical; }
</style>
