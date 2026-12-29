<script lang="ts">
  import { Action } from "../lib/action.svelte";
  import { api, type Computer, type Sync } from "../lib/api.svelte";
  import { ago, exact } from "../lib/format";
  import Confirm from "../ui/Confirm.svelte";
  import Notice from "../ui/Notice.svelte";

  let sync = $state.raw<Sync | null>(null);
  let entering = $state(false);
  let code = $state("");
  let removing = $state.raw<Computer | null>(null);
  let leaving = $state(false);
  const action = new Action();
  const others = $derived(sync?.computers ?? []);

  const act = (work: () => Promise<Sync>) => action.run(async () => void (sync = await work()));
  act(api.sync);

  // What the other computer does shows up here by itself.
  $effect(() => {
    const timer = setInterval(async () => {
      if (document.hidden || action.busy) return;
      try {
        sync = await api.sync();
      } catch {
        // The page says so when Portable isn't running.
      }
    }, 2000);
    return () => clearInterval(timer);
  });

  async function join(event: SubmitEvent) {
    event.preventDefault();
    if (await act(() => api.joinComputer(code))) {
      entering = false;
      code = "";
    }
  }
  const focus = (node: HTMLElement) => node.focus();
</script>

<section>
  <h2>Your computers</h2>
  <p class="muted">Have the same memories and tools on all of them. They connect straight to each other where they can, and nobody else can read what they send. Two computers sync while both are on.</p>
  {#if action.error}<p class="error" role="alert">{action.error}</p>{/if}
  {#if sync?.removed}<Notice tone="problem">This computer was removed by another one. Everything is still here, but no longer syncs.</Notice>{/if}

  {#if others.length}
    <ul class="rows" aria-label="Your computers">
      <li><div class="about"><p><strong>{sync!.name}</strong></p><p class="small muted">This computer</p></div>
        <button class="quiet" onclick={() => (leaving = true)}>Stop syncing</button></li>
      {#each others as c (c.id)}
        <li>
          <div class="about">
            <p><strong>{c.name}</strong></p>
            <p class="small muted">
              {#if c.synced_at}<span title={exact(c.synced_at)}>Synced {ago(c.synced_at)}</span>{:else if !c.trouble}Connecting…{:else}Not synced yet{/if}{#if c.trouble}. Can't reach it now, so it may be off{/if}
            </p>
          </div>
          <button class="quiet" aria-label="Remove {c.name}" onclick={() => (removing = c)}>Remove</button>
        </li>
      {/each}
    </ul>
  {/if}

  {#if sync?.invite}
    <div class="invite">
      <p>On your other computer, open Portable's settings, choose <strong>Enter a code</strong> and type:</p>
      <output class="code" aria-label="Code">{sync.invite.code}</output>
      <p class="small muted">It works once, for the next {Math.max(1, Math.ceil(sync.invite.seconds / 60))} min. Each computer will get the other's memories, and its tools with your sign-ins.</p>
      <div><button onclick={() => act(api.cancelInvite)}>Cancel</button></div>
    </div>
  {:else if entering}
    <form onsubmit={join}>
      <label for="code">Code from your other computer</label>
      <div class="row">
        <input id="code" bind:value={code} autocomplete="off" autocapitalize="characters" spellcheck="false" placeholder="7KQM-4XPD-9RTV" {@attach focus} />
        <button class="primary" disabled={action.busy || !code.trim()}>{action.busy ? "Connecting…" : "Connect"}</button>
        <button type="button" onclick={() => (entering = false)}>Cancel</button>
      </div>
      <p class="small muted">Each computer will get the other's memories, and its tools with your sign-ins.</p>
    </form>
  {:else if sync}
    <div class="row">
      <button disabled={action.busy} onclick={() => act(api.inviteComputer)}>Show a code</button>
      <button disabled={action.busy} onclick={() => (entering = true)}>Enter a code</button>
    </div>
  {/if}
</section>

{#if removing}
  <Confirm
    title="Remove {removing.name}?"
    detail="It stops syncing with all of your computers, and lets go of the sign-ins to your tools when it's next online. It keeps your memories. If you've lost it, also sign Portable out on each service's own website."
    action="Remove"
    run={() => act(() => api.removeComputer(removing!.id))}
    close={() => (removing = null)}
  />
{/if}
{#if leaving}
  <Confirm
    title="Stop syncing this computer?"
    detail="It keeps its memories and tools, but you'd have to sign in to those again. To sync again, you'd need a new code."
    action="Stop syncing"
    run={() => act(api.leaveComputers)}
    close={() => (leaving = false)}
  />
{/if}

<style>
  section { margin-top: 24px; }
  .rows > li { padding: 14px 0; }
  .about { display: grid; gap: 2px; }
  .invite, form { display: grid; gap: 10px; }
  .code { font: 600 22px/1.4 var(--mono); letter-spacing: 0.04em; user-select: all; }
  #code { max-width: 220px; }
</style>
