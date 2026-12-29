<script lang="ts">
  import { anyUnsaved } from "./lib/drafts.svelte";

  interface Update {
    version: string;
    installing: boolean;
    problem: string | null;
    canBeAutomatic: boolean;
  }
  // The desktop app sets this, and watches for the addresses below. In a
  // browser none of it happens.
  const app = window as { portableApp?: boolean; portableUpdate?: Update | null };
  let update = $state.raw(app.portableUpdate);
  let later = $state<string>();

  $effect(() => {
    const changed = () => (update = app.portableUpdate);
    changed();
    addEventListener("portable-update", changed);
    return () => removeEventListener("portable-update", changed);
  });

  // Restarting would lose these, so the app needs to know.
  const unsaved = $derived(anyUnsaved());
  $effect(() => {
    if (app.portableApp) location.href = unsaved ? "portable:unsaved" : "portable:saved";
  });
</script>

{#if update && (later !== update.version || update.installing)}
  <aside aria-label="Update" aria-live="polite">
    {#if update.installing}
      <p><strong>Updating to {update.version}…</strong></p>
      <p class="muted">Portable will reopen in a moment.</p>
    {:else}
      <p>
        <strong>Portable {update.version} is available.</strong>
        <a href="https://github.com/useportable/portable/releases/tag/v{encodeURIComponent(update.version)}" target="_blank" rel="noopener noreferrer">What's new</a>
      </p>
      {#if update.problem}<p class="error" role="alert">It didn't install: {update.problem}</p>{/if}
      {#if unsaved}<p class="muted">Save or discard your edits first.</p>{/if}
      <div>
        <button class="primary" disabled={unsaved} onclick={() => (location.href = "portable:update")}>
          {update.problem ? "Try again" : "Update"}
        </button>
        {#if update.canBeAutomatic}
          <button disabled={unsaved} onclick={() => (location.href = "portable:always-update")}>Install automatically</button>
        {/if}
        <button class="quiet" onclick={() => (later = update?.version)}>Later</button>
      </div>
      {#if update.canBeAutomatic}
        <p class="muted small">“Install automatically” also covers future updates. You can change this under Updates in the Portable icon's menu.</p>
      {/if}
    {/if}
  </aside>
{/if}

<style>
  aside {
    position: fixed; right: 16px; bottom: 16px; z-index: 4; display: grid; gap: 10px; width: min(380px, calc(100vw - 32px));
    padding: 16px; border: 1px solid var(--line); border-radius: 10px; background: var(--surface); box-shadow: var(--shadow);
    animation: appear 180ms ease-out;
  }
  p { overflow-wrap: anywhere; }
  @keyframes appear { from { opacity: 0; translate: 0 8px; } }
  @media (max-width: 860px) { aside { bottom: 76px; } }
  div { display: flex; flex-wrap: wrap; gap: 8px; }
</style>
