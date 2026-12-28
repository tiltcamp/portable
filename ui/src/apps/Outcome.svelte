<script lang="ts">
  import { list } from "../lib/format";
  import Copy from "../ui/Copy.svelte";
  import Notice from "../ui/Notice.svelte";
  import type { Connecting } from "./connecting.svelte";
  import { INSTRUCTION } from "./instruction";

  /** How connecting went, and what is left for the person to do. */
  let { connecting }: { connecting: Connecting } = $props();
  const done = $derived(connecting.at ? [] : connecting.done);
  const uninstructed = $derived(done.filter((d) => !d.instructed).map((d) => d.name));
</script>

{#each connecting.failed as f (f.name)}
  <Notice tone="problem" role="alert"><p><strong>{f.name} couldn't be connected.</strong> {f.why}</p></Notice>
{/each}

{#if done.length}
  <Notice tone="done" role="status">
    {#if done.length === 1}
      <p><strong>{done[0]!.name} is connected.</strong> {done[0]!.next}</p>
    {:else}
      <p><strong>{list(done.map((d) => d.name))} are connected.</strong></p>
      <ul>
        {#each done as d (d.name)}<li><strong>{d.name}:</strong> {d.next}</li>{/each}
      </ul>
    {/if}
    {#if uninstructed.length}
      <p>To have {done.length === 1 ? "it" : list(uninstructed)} use your memories without being asked, add this to its personal instructions:</p>
      <Copy text={INSTRUCTION} />
    {/if}
  </Notice>
{/if}

<style>
  ul { display: grid; gap: 4px; margin: 0; padding-left: 20px; }
</style>
