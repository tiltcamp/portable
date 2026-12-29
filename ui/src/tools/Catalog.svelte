<script lang="ts">
  import { Action } from "../lib/action.svelte";
  import { api, type KnownServer, type ToolServer } from "../lib/api.svelte";
  import SourceMark from "../ui/SourceMark.svelte";
  import AddServer from "./AddServer.svelte";
  import Trouble from "./Trouble.svelte";

  /** Well-known services to pick from, or a way to add any other. */
  let { have, done, close }: {
    /** How many are added, as that changes which are left. */
    have: number;
    done: (server: ToolServer) => unknown;
    /** Not given when there is nothing else to show. */
    close?: () => void;
  } = $props();

  const FEW = 8;
  let known = $state.raw<KnownServer[]>([]);
  let back = $state("");
  let query = $state("");
  let all = $state(false);
  /** The one that needs a key or an app, or "other" for one that isn't listed. */
  let form = $state.raw<KnownServer | "other" | null>(null);
  let adding = $state.raw<KnownServer | null>(null);
  const loading = new Action();
  const action = new Action();

  $effect(() => {
    void have;
    loading.run(async () => void ({ servers: known, back } = await api.toolCatalog()));
  });

  const words = $derived(query.toLowerCase().split(/\s+/).filter(Boolean));
  const matches = $derived(known.filter((k) => words.every((w) => `${k.name} ${k.about} ${k.app ?? ""}`.toLowerCase().includes(w))));
  const shown = $derived(all || words.length ? matches : matches.slice(0, FEW));

  async function pick(server: KnownServer) {
    if (server.access === "key" || (server.access === "own-app" && !server.app_made)) return void (form = server);
    adding = server;
    await action.run(async () => done(await api.addTools(server.url, server.name)));
    adding = null;
  }
</script>

{#if form}
  <AddServer {back} known={form === "other" ? undefined : form} done={async (server) => { await done(server); form = null; }} close={() => (form = null)} />
{:else}
  <h2>Add tools</h2>
  <p class="muted">Each of these is run by the company itself. Your apps can send it whatever they are working on.</p>
  <input type="search" bind:value={query} placeholder="Search {known.length} services" aria-label="Search services" />
  {#if loading.error || action.error}<Trouble text={loading.error || action.error} />{/if}
  <ul aria-label="Services">
    {#each shown as k (k.url)}
      <li>
        <button class="service" disabled={k.added || !!adding} onclick={() => pick(k)}>
          <SourceMark name={k.name} fallback="wrench" large />
          <span class="words">
            <strong>{k.name}</strong>
            <span class="small muted">{adding === k ? "Connecting…" : k.added ? "Added" : k.about}</span>
          </span>
        </button>
      </li>
    {/each}
  </ul>
  {#if words.length && !shown.length}<p role="status">Nothing here matches. You can still add it if its website gives you an address or command for MCP.</p>{/if}
  <div class="row">
    {#if !all && !words.length && matches.length > FEW}<button onclick={() => (all = true)}>Show all {matches.length}</button>{/if}
    <button onclick={() => (form = "other")}>Add one that isn't listed</button>
    {#if close}<button class="quiet" onclick={close}>Cancel</button>{/if}
  </div>
{/if}

<style>
  ul { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; margin: 0; padding: 0; list-style: none; }
  .service { justify-content: flex-start; gap: 12px; width: 100%; height: 100%; min-height: 60px; padding: 8px 12px; text-align: left; white-space: normal; }
  .words { display: grid; min-width: 0; }
  @media (max-width: 560px) { ul { grid-template-columns: 1fr; } }
</style>
