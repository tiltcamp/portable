<script lang="ts">
  import Icon from "./Icon.svelte";

  /** Which app, or person, something came from. Always show the name nearby. */
  let { name, large = false }: { name: string; large?: boolean } = $props();

  const you = $derived(name.toLowerCase() === "you");
  const initials = $derived.by(() => {
    if (you) return "You";
    const words = name.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
    const letters = words.length > 1 ? words[0]![0]! + words[1]![0]! : (words[0] ?? "?").slice(0, 2);
    return letters[0]!.toUpperCase() + letters.slice(1);
  });
  // The same every time for the same name.
  const colour = $derived([...name].reduce((sum, c) => (sum * 31 + c.codePointAt(0)!) % 9973, 7) % 6);
</script>

<span class={["mark", large && "large", you ? "you" : name === "Dreaming" ? "dreaming" : `c${colour}`]} aria-hidden="true">
  {#if name === "Dreaming"}<Icon name="moon" />{:else}{initials}{/if}
</span>

<style>
  .mark {
    display: inline-grid; flex: none; place-items: center; width: 22px; height: 22px; border-radius: 4px;
    font-size: 11px; line-height: 1; font-weight: 700; color: #fff;
  }
  .mark :global(svg) { width: 13px; height: 13px; }
  .large { width: 32px; height: 32px; border-radius: 6px; font-size: 14px; }
  .large :global(svg) { width: 18px; height: 18px; }
  .you { font-size: 9px; background: var(--surface); color: var(--ink); box-shadow: inset 0 0 0 1px var(--control); }
  .you.large { font-size: 12px; }
  .dreaming { background: var(--ink); color: var(--surface); }
  .c0 { background: #8a3b12; } .c1 { background: #1d4f91; } .c2 { background: #6a3d8f; }
  .c3 { background: #0f5f66; } .c4 { background: #8c2f55; } .c5 { background: #4f5b1b; }
</style>
