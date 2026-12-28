<script lang="ts">
  import type { Snippet } from "svelte";
  let { title, intro, actions, children }: { title: string; intro?: string; actions?: Snippet; children: Snippet } = $props();
</script>

<div class="page">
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
  @media (max-width: 860px) { .page { padding: 20px 16px 48px; } }
</style>
