<script lang="ts">
  import { api, message, type Account, type Choice, type Providers } from "./lib/api.svelte";
  import { exact } from "./lib/format";
  import AiForm from "./AiForm.svelte";

  let ai = $state.raw<Providers | null>(null);
  let accounts = $state.raw<Record<string, Account> | null>(null);
  let reserve = $state(0);
  let editing = $state("");
  let error = $state("");

  const chosen = $derived(ai?.chosen ?? []);
  const kind = (id: string) => ai?.providers.find((p) => p.id === id)?.kind;
  const free = $derived(ai?.providers.filter((p) => !chosen.some((c) => c.provider === p.id)) ?? []);
  const here = $derived(free.filter((p) => p.found && p.kind !== "service"));
  const plans = $derived(chosen.filter((c) => kind(c.provider) === "app").length);

  async function act(work?: () => Promise<unknown>) {
    error = "";
    try {
      await work?.();
      ai = await api.providers();
    } catch (e) {
      error = message(e);
    }
  }
  act();

  // The apps take a moment to answer, so this follows the rest of the page.
  async function check() {
    try {
      ({ accounts, reserve } = await api.accounts());
    } catch {
      accounts = {};
    }
  }
  check();

  const arrange = (order: string[], balance = ai!.balance) => act(() => api.arrangeAi(order, balance));
  function move(from: number, by: number) {
    const order = chosen.map((c) => c.provider);
    order.splice(from + by, 0, ...order.splice(from, 1));
    return arrange(order);
  }

  async function save(choice: Choice) {
    await api.addAi(choice);
    editing = "";
    await act();
  }

  const resets = (at: string | number) => (typeof at === "number" ? exact(new Date(at * 1000).toISOString()) : at);
</script>

{#snippet account(a?: Account)}
  {#if !accounts}
    <p class="small muted">Checking your plan…</p>
  {:else if a?.signed_in === false}
    <p class="small error">Not signed in. Open it once and sign in, then come back.</p>
  {:else if !a?.limits.length}
    <p class="small muted">It doesn't say how much is left.</p>
  {:else}
    {#each a.limits as l (l.name)}
      <div class="limit small muted">
        <span>{l.name}</span>
        <meter min="0" max="100" value={100 - l.used} low={reserve} aria-label="{l.name} left"></meter>
        <span>{Math.round(100 - l.used)}% left{#if l.resets && l.used}, resets {resets(l.resets)}{/if}</span>
      </div>
    {/each}
  {/if}
{/snippet}

{#snippet plan(name?: string | null)}
  {#if name}<span class="tag">{name} plan</span>{/if}
{/snippet}

<p class="muted">Portable needs an AI for some of what it does, such as dreaming. Choose which it may use. What it's working on, such as your memories, is sent to the one it picks.</p>
{#if error}<p class="error" role="alert">{error}</p>{/if}

{#if chosen.length}
  <section>
    <h2>Portable may use</h2>
    <ol>
      {#each chosen as c, i (c.provider)}
        <li>
          <div class="about">
            <p><strong>{c.name}</strong> {@render plan(accounts?.[c.provider]?.plan)}</p>
            {#if kind(c.provider) === "app"}
              {@render account(accounts?.[c.provider])}
            {:else}
              <p class="small muted">{c.model}{kind(c.provider) === "local" ? ", on this computer" : ""}</p>
            {/if}
          </div>
          <div class="buttons">
            {#if chosen.length > 1}
              <button class="quiet" aria-label="Move {c.name} up" disabled={i === 0} onclick={() => move(i, -1)}>↑</button>
              <button class="quiet" aria-label="Move {c.name} down" disabled={i === chosen.length - 1} onclick={() => move(i, 1)}>↓</button>
            {/if}
            {#if kind(c.provider) !== "app"}
              <button class="quiet" aria-label="Edit {c.name}" onclick={() => (editing = c.provider)}>Edit</button>
            {/if}
            <button class="danger quiet" aria-label="Stop using {c.name}" onclick={() => act(() => api.removeAi(c.provider))}>Remove</button>
          </div>
        </li>
      {/each}
    </ol>
    {#if chosen.length > 1}
      <div role="radiogroup" aria-label="Which to use" class="choices">
        <label><input type="radio" name="balance" checked={!ai!.balance} onchange={() => arrange(chosen.map((c) => c.provider), false)} />
          <span>Use the first one that's available</span></label>
        <label><input type="radio" name="balance" checked={ai!.balance} onchange={() => arrange(chosen.map((c) => c.provider), true)} />
          <span>Use whichever plan has the most left</span></label>
      </div>
      <p class="small muted">If one doesn't work, Portable tries the next.</p>
    {/if}
    {#if plans && reserve}
      <p class="small muted">Anything Portable does by itself leaves the last {reserve}% of your plans for you.</p>
    {/if}
  </section>
{/if}

{#if here.length || ai?.unsupported.length}
  <section>
    <h2>Found on this computer</h2>
    <ul>
      {#each here as p (p.id)}
        <li>
          <div class="about">
            <p><strong>{p.name}</strong> {@render plan(accounts?.[p.id]?.plan)}</p>
            {#if p.kind === "app"}{@render account(accounts?.[p.id])}{:else}<p class="small muted">Nothing leaves this computer. Small models may do less well.</p>{/if}
          </div>
          <button
            class="primary"
            aria-label="Use {p.name}"
            disabled={accounts?.[p.id]?.signed_in === false}
            onclick={() => (p.kind === "app" ? act(() => api.addAi({ provider: p.id })) : (editing = p.id))}>Use</button>
        </li>
      {/each}
      {#each ai?.unsupported ?? [] as u (u.name)}
        <li class="muted">
          <div class="about"><p><strong>{u.name}</strong></p><p class="small">{u.why}</p></div>
          <span class="small never">Can't be used</span>
        </li>
      {/each}
    </ul>
  </section>
{/if}

{#if ai}
  <section>
    {#if editing}
      {#key editing}
        <AiForm {ai} start={editing} {save} cancel={() => (editing = "")} />
      {/key}
    {:else}
      <div><button onclick={() => (editing = free.find((p) => p.kind === "service")?.id ?? "custom")}>Add an online service</button></div>
    {/if}
  </section>
{/if}

<style>
  section { display: grid; gap: 12px; margin-top: 32px; }
  h2 { font-size: 16px; }
  ol, ul { margin: 0; padding: 0; list-style: none; border-top: 1px solid var(--line); }
  li { display: flex; justify-content: space-between; align-items: center; gap: 12px; padding: 12px 0; border-bottom: 1px solid var(--line); }
  .about { min-width: 0; overflow-wrap: anywhere; }
  .buttons { display: flex; flex: none; }
  .buttons button { padding: 6px 9px; }
  .limit { display: flex; flex-wrap: wrap; align-items: center; gap: 0 10px; }
  .limit span:first-child { width: 60px; }
  meter { width: 110px; height: 12px; }
  .never { flex: none; }
  .choices { display: grid; gap: 6px; }
  .choices label { display: flex; align-items: center; gap: 8px; }
  .choices input { width: auto; accent-color: var(--accent); }
  @media (max-width: 560px) { ol li { flex-direction: column; align-items: start; } }
</style>
