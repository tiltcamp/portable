<script lang="ts">
  import { href } from "./lib/router.svelte";
  import Ai from "./Ai.svelte";
  import Apps from "./Apps.svelte";

  let { tab }: { tab: "apps" | "ai" } = $props();
  const TABS = [["apps", "Connected apps"], ["ai", "AI"]] as const;
</script>

<div class="page">
  <h1>Settings</h1>
  <nav aria-label="Settings">
    {#each TABS as [id, label] (id)}
      <a href={href({ kind: "settings", tab: id })} aria-current={tab === id ? "page" : undefined}>{label}</a>
    {/each}
  </nav>
  {#if tab === "ai"}<Ai />{:else}<Apps />{/if}
</div>

<style>
  .page { max-width: 680px; margin: 0 auto; padding: 40px 32px 80px; }
  h1 { font: 600 28px/1.25 var(--prose); }
  nav { display: flex; gap: 20px; margin: 14px 0 20px; border-bottom: 1px solid var(--line); }
  a { padding: 6px 0; margin-bottom: -1px; border-bottom: 2px solid transparent; color: var(--muted); text-decoration: none; }
  a:hover { color: var(--ink); }
  a[aria-current] { border-color: var(--accent); color: var(--ink); font-weight: 550; }
  @media (max-width: 860px) { .page { padding: 20px 20px 60px; } }
</style>
