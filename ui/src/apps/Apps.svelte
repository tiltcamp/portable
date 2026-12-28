<script lang="ts">
  import { Action } from "../lib/action.svelte";
  import { api, type App, type Found } from "../lib/api.svelte";
  import { focusOn } from "../lib/focus";
  import { ago, exact } from "../lib/format";
  import Confirm from "../ui/Confirm.svelte";
  import Icon from "../ui/Icon.svelte";
  import Page from "../ui/Page.svelte";
  import SourceMark from "../ui/SourceMark.svelte";
  import AddApp from "./AddApp.svelte";
  import { Connecting } from "./connecting.svelte";
  import Outcome from "./Outcome.svelte";

  let apps = $state.raw<App[] | null>(null);
  let found = $state.raw<Found[]>([]);
  const connecting = new Connecting();
  let adding = $state(false);
  let leaving = $state.raw<App | null>(null);
  const loading = new Action();

  const load = () => loading.run(async () => void ({ apps, found } = await api.apps()));
  $effect(() => {
    load();
    const timer = setInterval(load, 5000);
    return () => clearInterval(timer);
  });

  const connect = (which: Found[]) => connecting.run(which, load);

  async function disconnect(app: App) {
    await api.disconnect(app.id);
    connecting.clear();
    await load();
    focusOn("main h1");
  }
</script>

<Page title="Apps" intro="These AI apps share your memories and tools. Each has its own key, so you can disconnect one without affecting the rest.">
  {#if loading.error && !apps}<p class="error" role="alert">{loading.error}</p>{/if}

  {#if connecting.done.length || connecting.failed.length}<section><Outcome {connecting} /></section>{/if}

  {#if apps}
    <section aria-label="Your apps">
      {#if !apps.length}<p class="muted">No apps connected yet.</p>{/if}
      <ul class="rows">
        {#each apps as a (a.id)}
          <li>
            <SourceMark name={a.name} large />
            <div class="about">
              <p><strong>{a.name}</strong></p>
              <p class="small muted" title={a.last_used_at ? exact(a.last_used_at) : undefined}>
                {a.last_used_at ? `Last used ${ago(a.last_used_at)}` : "Not used yet"}{a.read_only ? ". Read only" : ""}
              </p>
            </div>
            <button class="quiet" aria-label="Disconnect {a.name}" onclick={() => (leaving = a)}>Disconnect</button>
          </li>
        {/each}
        {#each found as f (f.kind)}
          <li>
            <SourceMark name={f.name} large />
            <div class="about"><p><strong>{f.name}</strong></p><p class="small muted">Found on this computer</p></div>
            <button class={{ primary: found.length === 1 }} aria-label="Connect {f.name}" disabled={!!connecting.at} onclick={() => connect([f])}>
              {connecting.at === f.kind ? "Connecting…" : "Connect"}
            </button>
          </li>
        {/each}
      </ul>
      {#if found.length > 1}
        <div><button class="primary" disabled={!!connecting.at} onclick={() => connect(found)}>Connect all</button></div>
      {/if}
      {#if found.length}
        <p class="small muted">Connecting adds Portable to the app's settings and, where it can, a line to its instructions. Disconnecting takes both out again.</p>
      {/if}
    </section>
  {/if}

  <section>
    {#if adding}
      <AddApp added={load} close={() => ((adding = false), focusOn("main h1"))} />
    {:else}
      <div><button onclick={() => (adding = true)}><Icon name="plus" /> Connect another app</button></div>
      <p class="small muted">Any app that supports MCP can use Portable. You can also limit one to reading memories.</p>
    {/if}
  </section>
</Page>

{#if leaving}
  <Confirm
    title="Disconnect {leaving.name}?"
    detail="Its key stops working right away. Memories it saved stay."
    action="Disconnect"
    run={() => disconnect(leaving!)}
    close={() => (leaving = null)}
  />
{/if}
