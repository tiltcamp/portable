<script lang="ts">
  import { Action } from "../lib/action.svelte";
  import { api, type Account, type Ai, type Ais, type Choice, type Chosen } from "../lib/api.svelte";
  import { ALL, memories } from "../lib/router.svelte";
  import Confirm from "../ui/Confirm.svelte";
  import Icon from "../ui/Icon.svelte";
  import SourceMark from "../ui/SourceMark.svelte";
  import AiForm from "./AiForm.svelte";
  import Usage from "./Usage.svelte";

  let ai = $state.raw<Ais | null>(null);
  let accounts = $state.raw<Record<string, Account> | null>(null);
  let reserve = $state(0);
  let editing = $state("");
  let removing = $state.raw<Chosen | null>(null);
  const action = new Action();

  const chosen = $derived(ai?.chosen ?? []);
  const free = $derived(ai?.available.filter((a) => !chosen.some((c) => c.id === a.id)) ?? []);
  const here = $derived(free.filter((a) => a.found && a.kind !== "service"));
  const unusable = $derived(ai?.unsupported ?? []);

  const act = (work?: () => Promise<unknown>) =>
    action.run(async () => {
      await work?.();
      ai = await api.ais();
    });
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

  const order = () => chosen.map((c) => c.id);
  function move(from: number, by: number) {
    const ids = order();
    ids.splice(from + by, 0, ...ids.splice(from, 1));
    return act(() => api.arrangeAi(ids, ai!.balance));
  }

  async function save(choice: Choice) {
    await api.addAi(choice);
    editing = "";
    await act();
  }

  /** What using it costs, or where what it reads goes. */
  function effect(a: { id: string; kind: Ai["kind"] }) {
    if (a.kind === "local") return "Stays on this computer";
    if (a.kind === "service") return "Charged by use";
    const plan = accounts?.[a.id]?.plan;
    return plan ? `Uses your ${plan} plan` : "Uses your plan";
  }
</script>

{#snippet about(a: { id: string; name: string; kind: Ai["kind"] }, model?: string | null)}
  <SourceMark name={a.name} large />
  <div class="about">
    <p><strong>{a.name}</strong> <span class="muted">{model}</span></p>
    {#if accounts?.[a.id]?.signed_in !== false}<p class="small">{effect(a)}</p>{/if}
    {#if a.kind === "app"}<Usage account={accounts?.[a.id]} checking={!accounts} />{/if}
  </div>
{/snippet}

<section class="first">
  <h2>AI for Portable</h2>
  <p class="muted"><a href={memories(ALL, "dreaming")}>Dreaming</a> needs an AI. Portable uses the apps it finds on this computer, unless you remove them here. What it's working on, such as your memories, is sent to the one it picks.</p>
  {#if action.error}<p class="error" role="alert">{action.error}</p>{/if}

  {#if chosen.length}
    <ol class="rows" aria-label="Portable may use">
      {#each chosen as c, i (c.id)}
        <li>
          {@render about(c, c.model)}
          <div class="buttons">
            {#if chosen.length > 1}
              <button class="quiet icon" aria-label="Move {c.name} up" disabled={i === 0} onclick={() => move(i, -1)}><Icon name="arrow-up" /></button>
              <button class="quiet icon" aria-label="Move {c.name} down" disabled={i === chosen.length - 1} onclick={() => move(i, 1)}><Icon name="arrow-down" /></button>
            {/if}
            {#if c.kind !== "app"}
              <button class="quiet" aria-label="Edit {c.name}" onclick={() => (editing = c.id)}>Edit</button>
            {/if}
            <!-- Adding an app again takes a click, but a key would have to be found again. -->
            <button class="quiet" aria-label="Stop using {c.name}" onclick={() => (c.has_key ? (removing = c) : act(() => api.removeAi(c.id)))}>Remove</button>
          </div>
        </li>
      {/each}
    </ol>
    {#if chosen.length > 1}
      <div role="radiogroup" aria-label="Which to use" class="choices">
        <label class="check"><input type="radio" name="balance" checked={!ai!.balance} onchange={() => act(() => api.arrangeAi(order(), false))} /> Use the first one that's available</label>
        <label class="check"><input type="radio" name="balance" checked={ai!.balance} onchange={() => act(() => api.arrangeAi(order(), true))} /> Use whichever plan has the most left</label>
        <p class="small muted">If one doesn't work, Portable tries the next.</p>
      </div>
    {/if}
    {#if reserve && chosen.some((c) => c.kind === "app")}
      <p class="small muted">Anything Portable does by itself leaves the last {reserve}% of your plans for you.</p>
    {/if}
  {/if}
</section>

{#if here.length || unusable.length}
  <section>
    <h2>Found on this computer</h2>
    {#if here.length}
      <ul class="rows">
        {#each here as a (a.id)}
          <li>
            {@render about(a)}
            <button
              aria-label="Use {a.name}"
              disabled={action.busy || accounts?.[a.id]?.signed_in === false}
              onclick={() => (a.kind === "app" ? act(() => api.addAi({ id: a.id })) : (editing = a.id))}>Use</button>
          </li>
        {/each}
      </ul>
    {/if}
    {#if unusable.length}
      <details class="muted">
        <summary>{unusable.length === 1 ? `Portable can't use ${unusable[0]!.name}` : `${unusable.length} that Portable can't use`}</summary>
        {#each unusable as u (u.name)}<p class="small why"><strong>{u.name}:</strong> {u.why}</p>{/each}
      </details>
    {/if}
  </section>
{/if}

{#if ai}
  <section>
    {#if editing}
      {#key editing}
        <AiForm {ai} start={editing} {save} cancel={() => (editing = "")} />
      {/key}
    {:else}
      <div><button onclick={() => (editing = free.find((a) => a.kind === "service")?.id ?? "custom")}><Icon name="plus" /> Add an online service</button></div>
    {/if}
  </section>
{/if}

{#if removing}
  <Confirm
    title="Stop using {removing.name}?"
    detail="Portable will forget its API key."
    action="Remove"
    run={() => act(() => api.removeAi(removing!.id))}
    close={() => (removing = null)}
  />
{/if}

<style>
  .first { margin-top: 24px; }
  .rows > li { align-items: start; padding: 14px 0; }
  .about { display: grid; gap: 2px; }
  .buttons { display: flex; flex: none; }
  .choices { display: grid; gap: 8px; }
  .why { margin-top: 8px; }
  @media (max-width: 560px) { .rows > li { flex-wrap: wrap; } .buttons { margin-left: 44px; } .about { flex-basis: 60%; } }
</style>
