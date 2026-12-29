<script lang="ts">
  import { Action } from "../lib/action.svelte";
  import { api, type FoundServer, type ToolServer } from "../lib/api.svelte";
  import { focusOn } from "../lib/focus";
  import Confirm from "../ui/Confirm.svelte";
  import Icon from "../ui/Icon.svelte";
  import Notice from "../ui/Notice.svelte";
  import Page from "../ui/Page.svelte";
  import SourceMark from "../ui/SourceMark.svelte";
  import Activity from "./Activity.svelte";
  import Catalog from "./Catalog.svelte";
  import Server from "./Server.svelte";
  import Trouble from "./Trouble.svelte";

  let servers = $state.raw<ToolServer[] | null>(null);
  let found = $state.raw<FoundServer[]>([]);
  let adding = $state(false);
  let added = $state.raw<ToolServer | null>(null);
  let copying = $state.raw<FoundServer | null>(null);
  let removing = $state.raw<ToolServer | null>(null);
  // Apart, so that checking again doesn't wipe away why something else failed.
  const loading = new Action();
  const action = new Action();

  const waiting = $derived(servers?.some((s) => s.on && s.signed_out) ?? false);
  const usable = $derived(found.filter((f) => !f.problem));
  const unusable = $derived(found.filter((f) => f.problem));

  const load = () => loading.run(async () => void ({ servers, found } = await api.tools()));
  $effect(() => {
    load();
    const timer = setInterval(load, waiting ? 1500 : 5000);
    // They may have just signed in to something elsewhere.
    addEventListener("focus", load);
    return () => {
      clearInterval(timer);
      removeEventListener("focus", load);
    };
  });

  async function done(server: ToolServer) {
    added = server;
    adding = false;
    await load();
    focusOn("main h1");
  }

  async function copy(server: FoundServer) {
    copying = server;
    added = null;
    await action.run(async () => done(await api.importTools(server.app, server.name)));
    copying = null;
  }

  async function remove(server: ToolServer) {
    await api.removeTools(server.id);
    added = null;
    await load();
    focusOn("main h1");
  }

  const count = (n: number) => (n === 1 ? "1 tool" : `${n} tools`);
</script>

<Page title="Tools" intro="Give your AI apps new abilities. Add a tool server (MCP) once, here, and every connected app can use it.">
  {#if action.error || (loading.error && !servers)}<section><Trouble text={action.error || loading.error} /></section>{/if}

  {#if added && !added.signed_out}
    <section>
      <Notice tone="done" role="status">
        <p><strong>{added.name} is ready, with {count(added.tools.length)}.</strong> Your apps see it once you start a new conversation. Some need to be reopened.</p>
      </Notice>
    </section>
  {/if}

  {#if servers}
    {#if servers.length}
      <section aria-label="Your tool servers">
        <ul class="rows">
          {#each servers as s (s.id)}<Server server={s} signInUrl={added?.id === s.id ? added.sign_in_url : undefined} changed={load} remove={() => (removing = s)} />{/each}
        </ul>
      </section>
    {/if}

    <section>
      {#if adding || !servers.length}
        <Catalog have={servers.length} {done} close={servers.length ? () => ((adding = false), focusOn("main h1")) : undefined} />
      {:else}
        <div><button onclick={() => ((adding = true), (added = null))}><Icon name="plus" /> Add tools</button></div>
      {/if}
    </section>

    {#if servers.length}<Activity />{/if}

    {#if found.length}
      <section>
        <h2>Found in your other apps</h2>
        {#if usable.length}
          <p class="muted">Add one here to share it with every app. The app it came from keeps its own copy. Remove it there, or that app will have the same tools twice.</p>
          <ul class="rows">
            {#each usable as f (f.app + f.name)}
              <li>
                <SourceMark name={f.name} also={f.runs?.split(" ").at(-1)} fallback="wrench" large />
                <div class="about">
                  <p><strong>{f.name}</strong></p>
                  <p class="small muted">In {f.app_name}. {f.runs}</p>
                </div>
                <button aria-label="Add {f.name}" disabled={!!copying} onclick={() => copy(f)}>{copying === f ? "Connecting…" : "Add"}</button>
              </li>
            {/each}
          </ul>
        {/if}
        {#if unusable.length}
          <details class="muted">
            <summary>{unusable.length === 1 ? `Portable can't copy ${unusable[0]!.name}` : `${unusable.length} that Portable can't copy`}</summary>
            {#each unusable as u (u.app + u.name)}<p class="small why"><strong>{u.name}</strong> in {u.app_name}: {u.problem}</p>{/each}
          </details>
        {/if}
      </section>
    {/if}
  {/if}
</Page>

{#if removing}
  <Confirm
    title="Remove {removing.name}?"
    detail="Your apps lose its tools, and Portable forgets any keys you gave it."
    action="Remove"
    run={() => remove(removing!)}
    close={() => (removing = null)}
  />
{/if}

<style>
  .why { margin-top: 8px; }
</style>
