<script lang="ts">
  import { untrack } from "svelte";
  import { api, message, type Choice, type Providers } from "./lib/api.svelte";

  /** Sets up a service or a local model: those that need more than a click. */
  let { ai, start, save, cancel }: {
    ai: Providers;
    start: string;
    save: (choice: Choice) => Promise<void>;
    cancel: () => void;
  } = $props();

  let id = $state(untrack(() => start));
  const old = $derived(ai.chosen.find((c) => c.provider === id));
  let model = $state(untrack(() => old?.model ?? ""));
  let address = $state(untrack(() => old?.address ?? ""));
  let key = $state("");
  let models = $state.raw<string[]>([]);
  let error = $state("");
  let busy = $state(false);

  const provider = $derived(ai.providers.find((p) => p.id === id)!);
  const local = $derived(provider.kind === "local");
  const choices = $derived(ai.providers.filter((p) => p.kind === "service"));

  function pick() {
    [model, address, key, models, error] = [old?.model ?? "", old?.address ?? "", "", [], ""];
  }

  // Offer what the service has, once it has what it needs to tell us.
  $effect(() => {
    const asked = { provider: id, address, key };
    if (!local && !((key || old?.has_key) && (address || provider.address))) return;
    let stale = false;
    const timer = setTimeout(async () => {
      const found = await api.models(asked).catch(() => []);
      if (!stale) models = found;
    }, 400);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  });

  async function submit(event: Event) {
    event.preventDefault();
    busy = true;
    error = "";
    try {
      await save({ provider: id, model, address, key });
    } catch (e) {
      error = message(e);
    }
    busy = false;
  }
</script>

<form onsubmit={submit}>
  {#if local}
    <h2>{provider.name}</h2>
  {:else}
    <label>
      Service
      <select aria-label="Service" bind:value={id} onchange={pick}>
        {#each choices as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
      </select>
    </label>
    {#if id === "custom"}
      <label>
        Address
        <input bind:value={address} required placeholder="https://example.com/v1" />
        <span class="small muted">Anything that works like OpenAI's API.</span>
      </label>
    {/if}
    <label>
      Key
      <input type="password" aria-label="Key" bind:value={key} autocomplete="off" required={!old?.has_key && id !== "custom"} placeholder={old?.has_key ? "Saved" : ""} />
      <span class="small muted">Kept in Portable's encrypted database. The service may charge you for use.</span>
    </label>
  {/if}
  <label>
    Model
    <input bind:value={model} required list="models" />
    <datalist id="models">{#each models as m (m)}<option value={m}></option>{/each}</datalist>
  </label>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <div class="row">
    <button class="primary" disabled={busy}>Use {id === "custom" ? "this service" : provider.name}</button>
    <button type="button" onclick={cancel}>Cancel</button>
  </div>
</form>

<style>
  form { display: grid; gap: 14px; }
  h2 { font-size: 16px; }
  label { display: grid; gap: 5px; font-weight: 550; }
  label > * { font-weight: 400; }
</style>
