<script lang="ts">
  import { Action } from "../lib/action.svelte";
  import { api } from "../lib/api.svelte";
  import Copy from "../ui/Copy.svelte";
  import Notice from "../ui/Notice.svelte";
  import { INSTRUCTION } from "./instruction";

  /** Connects an app by hand: makes it a key, and says where to put it. */
  let { added, close }: { added: () => unknown; close: () => void } = $props();

  const PRESETS = ["Claude Code", "Claude Desktop", "Codex", "Other"] as const;
  const url = `${location.origin.replace("localhost", "127.0.0.1")}/mcp`;

  let preset = $state<(typeof PRESETS)[number]>("Other");
  let name = $state("");
  let readOnly = $state(false);
  let app = $state.raw<{ name: string; token: string; program: string } | null>(null);
  const action = new Action();

  /** Claude Desktop can't use a local address, so it launches Portable instead. */
  const desktopConfig = (program: string, token: string) =>
    JSON.stringify({ mcpServers: { portable: { command: program, args: ["connect"], env: { PORTABLE_TOKEN: token } } } }, null, 2);

  function add(event: Event) {
    event.preventDefault();
    return action.run(async () => {
      const program = await api.program();
      app = { ...(await api.addApp(preset === "Other" ? name : preset, readOnly)), program };
      await added();
    });
  }
</script>

{#if app}
  <h2>Finish connecting {app.name}</h2>
  {#if preset === "Claude Code"}
    <p>Run this in a terminal, then start a new Claude Code session:</p>
    <Copy text={`claude mcp add --scope user --transport http portable ${url} --header "Authorization: Bearer ${app.token}"`} />
  {:else if preset === "Claude Desktop"}
    <p>In Claude, open Settings, then Developer, then Edit Config. Put this in the file it shows you:</p>
    <Copy text={desktopConfig(app.program, app.token)} />
    <p>If the file already has <code>mcpServers</code>, add only the <code>portable</code> part inside it. Then quit Claude and open it again.</p>
  {:else if preset === "Codex"}
    <p>Set this wherever Codex runs, such as your shell profile:</p>
    <Copy text={`export PORTABLE_TOKEN=${app.token}`} />
    <p>Then run this once:</p>
    <Copy text={`codex mcp add portable --url ${url} --bearer-token-env-var PORTABLE_TOKEN`} />
  {:else}
    <p>Add an MCP server (Streamable HTTP) with this address:</p>
    <Copy text={url} />
    <p>and this header:</p>
    <Copy text={`Authorization: Bearer ${app.token}`} />
  {/if}
  <p>If the app doesn't use your memories on its own, add this to its personal instructions:</p>
  <Copy text={INSTRUCTION} />
  <Notice tone="ask"><p>Copy the key now, as it is shown only once. Anyone who has it can use your memories and tools from this computer.</p></Notice>
  <div><button onclick={close}>Done</button></div>
{:else}
  <h2>Connect another app</h2>
  <form onsubmit={add}>
    <div class="field">
      <span id="which">App</span>
      <div class="row" role="radiogroup" aria-labelledby="which">
        {#each PRESETS as p (p)}
          <label class="check choice"><input type="radio" name="preset" value={p} bind:group={preset} />{p}</label>
        {/each}
      </div>
    </div>
    {#if preset === "Other"}
      <label class="field"><span>App name</span><input bind:value={name} required maxlength="80" /></label>
    {/if}
    <label class="check"><input type="checkbox" bind:checked={readOnly} /> Read only: it can't change your memories or use your other tools</label>
    {#if action.error}<p class="error" role="alert">{action.error}</p>{/if}
    <div class="row">
      <button class="primary" disabled={action.busy}>Connect</button>
      <button type="button" onclick={close}>Cancel</button>
    </div>
  </form>
{/if}

<style>
  form { display: grid; gap: 16px; }
  .choice { min-height: 36px; padding: 0 12px; border: 1px solid var(--control); border-radius: 6px; cursor: pointer; }
  .choice:has(:checked) { background: var(--selected); }
  .choice:has(:focus-visible) { outline: 2px solid var(--accent); outline-offset: 2px; }
  .choice input:focus-visible { outline: none; }
</style>
