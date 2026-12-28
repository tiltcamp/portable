<script lang="ts">
  import { Action } from "../lib/action.svelte";
  import { api, type App, type Connected, type Found } from "../lib/api.svelte";
  import { focusOn } from "../lib/focus";
  import { ago, exact } from "../lib/format";
  import Confirm from "../ui/Confirm.svelte";
  import Copy from "../ui/Copy.svelte";
  import Icon from "../ui/Icon.svelte";
  import Notice from "../ui/Notice.svelte";
  import Page from "../ui/Page.svelte";
  import SourceMark from "../ui/SourceMark.svelte";
  import AddApp from "./AddApp.svelte";
  import { INSTRUCTION } from "./instruction";

  let apps = $state.raw<App[] | null>(null);
  let found = $state.raw<Found[]>([]);
  let connecting = $state("");
  let connected = $state.raw<Connected | null>(null);
  let adding = $state(false);
  let leaving = $state.raw<App | null>(null);
  // Apart, so that checking again doesn't wipe away why something else failed.
  const loading = new Action();
  const action = new Action();

  const load = () => loading.run(async () => void ({ apps, found } = await api.apps()));
  $effect(() => {
    load();
    const timer = setInterval(load, 5000);
    return () => clearInterval(timer);
  });

  async function connect(app: Found) {
    connecting = app.kind;
    connected = null;
    await action.run(async () => {
      connected = await api.connect(app.kind);
      await load();
    });
    connecting = "";
  }

  async function disconnect(app: App) {
    await api.disconnect(app.id);
    connected = null;
    await load();
    focusOn("main h1");
  }
</script>

<Page title="Apps" intro="These AI apps share your memories and tools. Each has its own key, so you can disconnect one without affecting the rest.">
  {#if action.error || (loading.error && !apps)}<p class="error" role="alert">{action.error || loading.error}</p>{/if}

  {#if connected}
    <section>
      <Notice tone="done" role="status">
        <p><strong>{connected.name} is connected.</strong> {connected.next}</p>
        {#if !connected.instructed}
          <p>To have it use your memories without being asked, add this to its personal instructions:</p>
          <Copy text={INSTRUCTION} />
        {/if}
      </Notice>
    </section>
  {/if}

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
            <button class="primary" aria-label="Connect {f.name}" disabled={!!connecting} onclick={() => connect(f)}>
              {connecting === f.kind ? "Connecting…" : "Connect"}
            </button>
          </li>
        {/each}
      </ul>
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
