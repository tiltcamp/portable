<script lang="ts">
  import { untrack } from "svelte";
  import { Action } from "../lib/action.svelte";
  import { api, type Ais, type Choice } from "../lib/api.svelte";

  /** Sets up a service or a local model: those that need more than a click. */
  let { ai, start, save, cancel }: {
    ai: Ais;
    start: string;
    save: (choice: Choice) => Promise<void>;
    cancel: () => void;
  } = $props();

  let id = $state(untrack(() => start));
  const old = $derived(ai.chosen.find((c) => c.id === id));
  let model = $state(untrack(() => old?.model ?? ""));
  let address = $state(untrack(() => old?.address ?? ""));
  let key = $state("");
  let models = $state.raw<string[]>([]);
  /** Whether to offer those, rather than somewhere to type. */
  let listed = $state(false);
  const action = new Action();

  const service = $derived(ai.available.find((p) => p.id === id)!);
  const local = $derived(service.kind === "local");
  const choices = $derived(ai.available.filter((p) => p.kind === "service"));

  function pick() {
    [model, address, key, models, listed] = [old?.model ?? "", old?.address ?? "", "", [], false];
  }

  // Offer what the service has, once it has what it needs to tell us.
  $effect(() => {
    const asked = { id, address, key };
    if (!local && !((key || old?.has_key) && (address || service.address))) return;
    let stale = false;
    const timer = setTimeout(async () => {
      const found = await api.models(asked).catch((): string[] => []);
      if (stale) return;
      models = found;
      // Not from under someone who is typing.
      listed = found.length > 0 && (!model || found.includes(model));
    }, 400);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  });

  const OTHER = "other";
  function choose(value: string) {
    listed = value !== OTHER;
    model = listed ? value : "";
  }

  function submit(event: Event) {
    event.preventDefault();
    return action.run(() => save({ id, model, address, key }));
  }
</script>

<form onsubmit={submit}>
  {#if local}
    <h2>{service.name}</h2>
  {:else}
    <label class="field">
      <span>Service</span>
      <select aria-label="Service" bind:value={id} onchange={pick}>
        {#each choices as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
      </select>
    </label>
    {#if id === "custom"}
      <label class="field">
        <span>Address</span>
        <input bind:value={address} required placeholder="https://example.com/v1" />
        <span class="small muted">Anything that works like OpenAI's API.</span>
      </label>
    {/if}
    <label class="field">
      <span>API key</span>
      <input type="password" aria-label="API key" bind:value={key} autocomplete="off" required={!old?.has_key && id !== "custom"} placeholder={old?.has_key ? "Saved" : ""} />
      <span class="small muted">Kept in Portable's encrypted database. The service may charge you for use.</span>
    </label>
  {/if}
  <label class="field">
    <span>Model</span>
    {#if listed}
      <select aria-label="Model" value={model} onchange={(e) => choose(e.currentTarget.value)} required>
        <option value="" disabled>Choose one</option>
        {#each models as m (m)}<option value={m}>{m}</option>{/each}
        <option value={OTHER}>Another model…</option>
      </select>
    {:else}
      <input aria-label="Model" bind:value={model} required />
    {/if}
    {#if local}<span class="small muted">Small models may do less well.</span>{/if}
  </label>
  {#if action.error}<p class="error" role="alert">{action.error}</p>{/if}
  <div class="row">
    <button class="primary" disabled={action.busy}>Use {id === "custom" ? "this service" : service.name}</button>
    <button type="button" onclick={cancel}>Cancel</button>
  </div>
</form>

<style>
  form { display: grid; gap: 16px; }
</style>
