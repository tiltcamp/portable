<script lang="ts">
  import { diffWordsWithSpace } from "diff";
  let { before, after }: { before: string; after: string } = $props();

  const parts = $derived(
    // Very long texts could take too long to compare, so show both instead.
    diffWordsWithSpace(before, after, { timeout: 200 }) ?? [
      { value: before, added: false, removed: true },
      { value: after, added: true, removed: false },
    ],
  );
</script>

<p class="diff">{#each parts as part, i (i)}{#if part.added}<ins>{part.value}</ins>{:else if part.removed}<del>{part.value}</del>{:else}{part.value}{/if}{/each}</p>

<style>
  .diff { max-height: 320px; overflow-y: auto; white-space: pre-wrap; overflow-wrap: anywhere; }
</style>
