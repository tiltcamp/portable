<script lang="ts">
  /** Why a server didn't work: a sentence, then whatever it printed. */
  let { text, before = "" }: { text: string; before?: string } = $props();

  const at = $derived(text.indexOf("\n"));
  const sentence = $derived(before + (at < 0 ? text : text.slice(0, at)));
  const printed = $derived(at < 0 ? "" : text.slice(at + 1));
</script>

<div class="trouble" role="alert">
  <p class="error">{sentence.charAt(0).toUpperCase() + sentence.slice(1)}</p>
  {#if printed}<pre>{printed}</pre>{/if}
</div>

<style>
  .trouble { display: grid; gap: 8px; min-width: 0; overflow-wrap: anywhere; }
  pre {
    max-height: 180px; margin: 0; padding: 10px 12px; overflow: auto; border-radius: 6px; background: var(--chrome);
    font: 13px/18px var(--mono); white-space: pre-wrap;
  }
</style>
