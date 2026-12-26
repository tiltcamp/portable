<script lang="ts">
  import { api, message, type Client } from "./lib/api.svelte";
  import { ago, exact } from "./lib/format";
  import Confirm from "./Confirm.svelte";
  import Copy from "./Copy.svelte";

  const PRESETS = ["Claude Code", "Claude Desktop", "Codex", "Other"] as const;
  const url = `${location.origin.replace("localhost", "127.0.0.1")}/mcp`;

  let clients = $state.raw<Client[] | null>(null);
  let error = $state("");
  let preset = $state<(typeof PRESETS)[number]>("Claude Code");
  let name = $state("");
  let readOnly = $state(false);
  let busy = $state(false);
  let added = $state.raw<{ preset: string; name: string; token: string; program: string } | null>(null);
  let revoking = $state.raw<Client | null>(null);

  const active = $derived(clients?.filter((c) => !c.revoked_at) ?? []);

  async function load() {
    try {
      clients = await api.clients();
      error = "";
    } catch (e) {
      error = message(e);
    }
  }
  $effect(() => {
    load();
    const timer = setInterval(load, 5000);
    return () => clearInterval(timer);
  });

  /** Claude Desktop can't use a local address, so it launches Portable instead. */
  const desktopConfig = (program: string, token: string) =>
    JSON.stringify(
      { mcpServers: { portable: { command: program, args: ["connect"], env: { PORTABLE_TOKEN: token } } } },
      null,
      2,
    );

  async function add(event: Event) {
    event.preventDefault();
    busy = true;
    try {
      const program = await api.program();
      const client = await api.addClient(preset === "Other" ? name : preset, readOnly);
      added = { preset, name: client.name, token: client.token, program };
      name = "";
      await load();
    } catch (e) {
      error = message(e);
    }
    busy = false;
  }
</script>

<div class="page">
  <h1>Connected apps</h1>
  <p class="muted">Each app gets its own key, so you can disconnect one without affecting the rest.</p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#if active.length}
    <ul>
      {#each active as c (c.id)}
        <li>
          <div>
            <strong>{c.name}</strong>
            {#if !c.scopes.includes("memory:write")}<span class="tag">Read only</span>{/if}
            <div class="small muted" title={c.last_used_at ? exact(c.last_used_at) : undefined}>
              {c.last_used_at ? `Last used ${ago(c.last_used_at)}` : "Not used yet"}
            </div>
          </div>
          <button class="danger quiet" aria-label="Disconnect {c.name}" onclick={() => (revoking = c)}>Disconnect</button>
        </li>
      {/each}
    </ul>
  {:else if clients}
    <p class="none muted">No apps connected yet.</p>
  {/if}

  {#if added}
    <section>
      <h2>Finish connecting {added.name}</h2>
      {#if added.preset === "Claude Code"}
        <p>Run this in a terminal, then start a new Claude Code session:</p>
        <Copy text={`claude mcp add --scope user --transport http portable ${url} --header "Authorization: Bearer ${added.token}"`} />
      {:else if added.preset === "Claude Desktop"}
        <p>In Claude, open Settings, then Developer, then Edit Config. Put this in the file it shows you:</p>
        <Copy text={desktopConfig(added.program, added.token)} />
        <p>If the file already has <code>mcpServers</code>, add only the <code>portable</code> part inside it. Then quit Claude and open it again.</p>
      {:else if added.preset === "Codex"}
        <p>Set this wherever Codex runs, such as your shell profile:</p>
        <Copy text={`export PORTABLE_TOKEN=${added.token}`} />
        <p>Then run this once:</p>
        <Copy text={`codex mcp add portable --url ${url} --bearer-token-env-var PORTABLE_TOKEN`} />
      {:else}
        <p>Add an MCP server (Streamable HTTP) with this address:</p>
        <Copy text={url} />
        <p>and this header:</p>
        <Copy text={`Authorization: Bearer ${added.token}`} />
      {/if}
      <p>If the app doesn't use your memory on its own, add this to its personal instructions:</p>
      <Copy text="At the start of each conversation, call Portable's memory_open. Save anything worth remembering." />
      <p class="notice">The key is shown only once. Anyone who has it can use your memory from this computer.</p>
      <div><button onclick={() => (added = null)}>Done</button></div>
    </section>
  {:else}
    <section>
      <h2>Connect an app</h2>
      <form onsubmit={add}>
        <div class="row" role="radiogroup" aria-label="App">
          {#each PRESETS as p (p)}
            <label class="choice"><input type="radio" name="preset" value={p} bind:group={preset} />{p}</label>
          {/each}
        </div>
        {#if preset === "Other"}
          <label>App name <input bind:value={name} required maxlength="80" /></label>
        {/if}
        <label class="row"><input type="checkbox" bind:checked={readOnly} /> Read only: it can't change your memory</label>
        <div><button class="primary" disabled={busy}>Connect</button></div>
      </form>
    </section>
  {/if}
</div>

{#if revoking}
  <Confirm
    title="Disconnect {revoking.name}?"
    detail="Its key stops working right away. Memories it saved stay."
    action="Disconnect"
    run={async () => {
      await api.revokeClient(revoking!.id);
      await load();
    }}
    close={() => (revoking = null)}
  />
{/if}

<style>
  .page { max-width: 680px; margin: 0 auto; padding: 40px 32px 80px; }
  h1 { font: 600 28px/1.25 var(--prose); margin-bottom: 4px; }
  h2 { font-size: 16px; }
  ul { margin: 24px 0 0; padding: 0; list-style: none; border-top: 1px solid var(--line); }
  li { display: flex; justify-content: space-between; align-items: center; gap: 12px; padding: 12px 0; border-bottom: 1px solid var(--line); overflow-wrap: anywhere; }
  .none { margin-top: 24px; }
  section, form { display: grid; gap: 14px; }
  section { margin-top: 36px; }
  .choice { display: flex; align-items: center; gap: 7px; padding: 8px 14px; border: 1px solid var(--line); border-radius: 8px; cursor: pointer; }
  .choice:has(:checked) { border-color: var(--accent); background: var(--tint); }
  .choice:has(:focus-visible) { outline: 2px solid var(--accent); outline-offset: 2px; }
  .choice input { width: auto; accent-color: var(--accent); }
  @media (max-width: 860px) { .page { padding: 20px 20px 60px; } }
</style>
