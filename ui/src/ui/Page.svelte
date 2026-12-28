<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";
  let { title, intro, back, actions, children }: {
    title: string;
    intro?: string;
    /** Where to go back to, when this covers what led here. */
    back?: string;
    actions?: Snippet;
    children: Snippet;
  } = $props();
</script>

<div class="page">
  {#if back}<a class="back" href={back}><Icon name="back" /> Back</a>{/if}
  <header>
    <h1 tabindex="-1">{title}</h1>
    {@render actions?.()}
  </header>
  {#if intro}<p class="intro muted">{intro}</p>{/if}
  {@render children()}
</div>

<style>
  .page { max-width: 704px; margin: 0 auto; padding: 32px 32px 80px; }
  header { display: flex; align-items: center; justify-content: space-between; gap: 16px; }
  .intro { max-width: 58ch; margin-top: 6px; }
  .page > :global(section) { display: grid; gap: 12px; margin-top: 32px; }
  .back { display: none; }
  @media (max-width: 860px) {
    .page { padding: 20px 16px 48px; }
    .back { display: inline-flex; align-items: center; gap: 2px; min-height: 44px; margin-top: -12px; text-decoration: none; }
  }
</style>
