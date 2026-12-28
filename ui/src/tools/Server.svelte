<script lang="ts">
  import { Action } from "../lib/action.svelte";
  import { api, type ToolServer } from "../lib/api.svelte";
  import Icon from "../ui/Icon.svelte";
  import SourceMark from "../ui/SourceMark.svelte";
  import Switch from "../ui/Switch.svelte";
  import SignIn from "./SignIn.svelte";
  import Trouble from "./Trouble.svelte";

  /** One server, which opens up to show its tools. */
  let { server, signInUrl, changed, remove }: { server: ToolServer; signInUrl?: string; changed: () => Promise<unknown>; remove: () => void } = $props();

  let open = $state(false);
  const id = $props.id();
  const action = new Action();
  const act = (work: () => Promise<unknown>) =>
    action.run(async () => {
      try {
        await work();
      } finally {
        await changed();
      }
    });

  const version = $derived(server.icon);
  let picture = $state.raw<string | null>(null);
  $effect(() => {
    if (!version) picture = null;
    else api.toolIcon(server.id).then((image) => (picture = image), () => {});
  });

  const on = $derived(server.tools.filter((t) => t.on).length);
  const total = $derived(server.tools.length);
  const summary = $derived(
    !server.on ? "Off"
    : server.signed_out ? "Not signed in"
    : on < total ? `${on} of ${total} tools on`
    : total === 1 ? "1 tool" : `${total} tools`,
  );
</script>

<li class="server">
  <div class="head">
    <SourceMark name={server.name} also={server.runs.split(" ").at(-1)} image={picture} fallback="wrench" large />
    <button class="quiet name" aria-expanded={open} aria-controls={id} onclick={() => (open = !open)}>
      <span class="words">
        <strong>{server.name}</strong>
        <span class="small muted">{summary}. {server.runs}</span>
      </span>
      <span class={["arrow", open && "open"]}><Icon name="down" /></span>
    </button>
    <Switch label="Use {server.name}" on={server.on} change={(on) => act(() => api.switchTools(server.id, on))} />
  </div>

  {#if server.signed_out && server.on}
    <div class="more trouble">
      <SignIn {server} url={signInUrl} />
      {#if server.error}<Trouble text={server.error} />{/if}
    </div>
  {:else if server.error && server.on}
    <div class="more trouble">
      <Trouble before="Didn't work the last time: " text={server.error} />
      <div><button disabled={action.busy} onclick={() => act(() => api.refreshTools(server.id))}>{action.busy ? "Connecting…" : "Try again"}</button></div>
    </div>
  {:else if action.error}
    <div class="more"><Trouble text={action.error} /></div>
  {/if}

  {#if open}
    <div class="more" {id}>
      <ul class="rows">
        {#each server.tools as t (t.name)}
          <li class={{ off: !t.on || !server.on }}>
            <div class="about">
              <p><strong>{t.title ?? t.name}</strong> {#if t.read_only}<span class="small muted">Only reads</span>{/if}</p>
              {#if t.description}<p class="small muted description" title={t.description}>{t.description}</p>{/if}
            </div>
            <Switch label="Use {t.title ?? t.name}" on={t.on} disabled={!server.on} change={(on) => act(() => api.switchTools(server.id, on, t.name))} />
          </li>
        {:else}
          <li class="muted">{server.signed_out ? "Its tools show here once you sign in." : "It has no tools."}</li>
        {/each}
      </ul>
      <div class="row">
        <button class="quiet" disabled={action.busy} onclick={() => act(() => api.refreshTools(server.id))}>Check for new tools</button>
        <button class="quiet danger" aria-label="Remove {server.name}" onclick={remove}>Remove</button>
      </div>
    </div>
  {/if}
</li>

<style>
  .server { display: grid; gap: 8px; }
  .head { display: flex; align-items: center; gap: 12px; min-width: 0; }
  .name { flex: 1; justify-content: space-between; min-width: 0; margin: -4px 0; padding: 4px 8px 4px 6px; text-align: left; white-space: normal; }
  .words { display: grid; min-width: 0; overflow-wrap: anywhere; }
  .arrow { display: grid; color: var(--muted); transition: rotate 120ms; }
  .open { rotate: 180deg; }
  .more { display: grid; gap: 8px; margin-left: 50px; }
  .trouble { padding-bottom: 6px; }
  .more .rows > li:last-child { border-bottom: 0; }
  .more .row { margin: 0 0 6px -12px; }
  .off .about { opacity: 0.6; }
  .description { display: -webkit-box; overflow: hidden; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; }
  @media (max-width: 560px) { .more { margin-left: 0; } }
</style>
