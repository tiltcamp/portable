<script lang="ts">
  import { untrack } from "svelte";
  import { api, message, type Providers } from "./lib/api.svelte";

  let { ai, done, cancel }: { ai: Providers; done: () => Promise<void>; cancel?: () => void } = $props();

  // Those that would work right away come first.
  const groups = $derived([
    { label: "Apps on this computer", kind: "app" as const },
    { label: "Models on this computer", kind: "local" as const },
    { label: "Online services", kind: "service" as const },
  ].map((g) => ({ ...g, providers: ai.providers.filter((p) => p.kind === g.kind && (p.found || p.id === ai.chosen?.provider)) })));

  const start = untrack(() => ai);
  let id = $state(start.chosen?.provider ?? start.providers.find((p) => p.found)?.id ?? "custom");
  let model = $state(start.chosen?.model ?? "");
  let address = $state(start.chosen?.address ?? "");
  let key = $state("");
  let models = $state.raw<string[]>([]);
  let error = $state("");
  let busy = $state(false);

  const provider = $derived(ai.providers.find((p) => p.id === id)!);
  const saved = $derived(ai.chosen?.provider === id && ai.chosen.has_key);
  const choice = $derived({ provider: id, model, address, key });

  function pick() {
    [model, address, key, models, error] = ["", "", "", [], ""];
    if (id === ai.chosen?.provider) [model, address] = [ai.chosen.model ?? "", ai.chosen.address ?? ""];
  }

  // Offer what the service has, once it has what it needs to tell us.
  $effect(() => {
    const ready = provider.kind === "local" || (provider.kind === "service" && (key || saved) && (address || provider.address));
    if (!ready) return;
    const asked = { provider: id, address, key };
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

  async function save(event: Event) {
    event.preventDefault();
    busy = true;
    error = "";
    try {
      await api.choose(choice);
      await done();
    } catch (e) {
      error = message(e);
    }
    busy = false;
  }
</script>

<form onsubmit={save}>
  <label>
    AI to use
    <select bind:value={id} onchange={pick}>
      {#each groups as g (g.kind)}
        {#if g.providers.length}
          <optgroup label={g.label}>
            {#each g.providers as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
          </optgroup>
        {/if}
      {/each}
    </select>
  </label>
  {#if provider.kind === "app"}
    <p class="small muted">Uses the {provider.name} you already have, and counts towards your plan. Your memories are sent to the company behind it.</p>
  {:else}
    {#if provider.kind === "local"}
      <p class="small muted">Your memories stay on this computer. Small models may tidy less well.</p>
    {:else}
      <p class="small muted">Your memories are sent to this service, which may charge you.</p>
    {/if}
    {#if provider.id === "custom" || address}
      <label>Address <input bind:value={address} required placeholder="https://example.com/v1" /></label>
    {/if}
    {#if provider.kind === "service"}
      <label>
        Key
        <input type="password" bind:value={key} autocomplete="off" required={!saved && provider.id !== "custom"} placeholder={saved ? "Saved" : ""} />
      </label>
    {/if}
    <label>
      Model
      <input bind:value={model} required list="models" />
      <datalist id="models">{#each models as m (m)}<option value={m}></option>{/each}</datalist>
    </label>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <div class="row">
    <button class="primary" disabled={busy}>Use {provider.id === "custom" ? "this" : provider.name}</button>
    {#if cancel}<button type="button" onclick={cancel}>Cancel</button>{/if}
  </div>
</form>

<style>
  form { display: grid; gap: 14px; }
  label { display: grid; gap: 5px; font-weight: 550; }
  label > * { font-weight: 400; }
</style>
