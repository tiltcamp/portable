<script lang="ts">
  import type { Snippet } from "svelte";
  let { label, title, end = false, trigger, children }: {
    /** For screen readers, when the trigger has no words. */
    label?: string;
    title?: string;
    /** Lines its right edge up with the trigger's. */
    end?: boolean;
    trigger: Snippet;
    children: Snippet<[close: () => void]>;
  } = $props();

  let open = $state(false);
  let root: HTMLElement;
  let button: HTMLButtonElement;

  function close() {
    open = false;
  }
  function key(e: KeyboardEvent) {
    if (e.key !== "Escape" || !open) return;
    e.stopPropagation();
    close();
    button.focus();
  }
</script>

<svelte:window onpointerdown={(e) => !root.contains(e.target as Node) && close()} />

<!-- svelte-ignore a11y_no_static_element_interactions: only catches Escape from what is inside -->
<div class="menu" bind:this={root} onkeydown={key} onfocusout={(e) => e.relatedTarget && !root.contains(e.relatedTarget as Node) && close()}>
  <button bind:this={button} class={["quiet", label && "icon"]} aria-label={label} {title} aria-expanded={open} onclick={() => (open = !open)}>{@render trigger()}</button>
  {#if open}<div class={["items", end && "end"]}>{@render children(close)}</div>{/if}
</div>

<style>
  .menu { position: relative; min-width: 0; }
  .menu > button { max-width: 100%; }
  .items {
    position: absolute; z-index: 5; top: calc(100% + 4px); left: 0; display: grid; min-width: 220px; max-width: min(340px, 90vw); max-height: 60vh;
    padding: 4px; overflow-y: auto; border: 1px solid var(--line); border-radius: 10px; background: var(--surface); box-shadow: var(--shadow);
    animation: appear 120ms ease-out;
  }
  .end { left: auto; right: 0; min-width: 180px; }
  .items :global(:is(a, button)) {
    display: flex; justify-content: flex-start; gap: 8px; min-height: 34px; padding: 6px 10px; border: 0; border-radius: 6px;
    background: none; color: var(--ink); text-decoration: none; align-items: center;
  }
  .items :global(.danger) { color: var(--danger); }
  .items :global(:is(a, button):hover) { background: var(--hover); }
  .items :global([aria-current]) { background: var(--selected); }
  @keyframes appear { from { opacity: 0; translate: 0 -4px; } }
</style>
