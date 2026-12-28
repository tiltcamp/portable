<script lang="ts">
  import type { Account } from "../lib/api.svelte";
  import { exact } from "../lib/format";

  /** What is left of a plan, as far as its app will say. */
  let { account, checking }: { account?: Account; checking: boolean } = $props();
  const resets = (at: string | number) => (typeof at === "number" ? exact(new Date(at * 1000).toISOString()) : at);
</script>

{#if checking}
  <p class="small muted">Checking your plan…</p>
{:else if account?.signed_in === false}
  <p class="small error">Not signed in. Open it once and sign in, then come back.</p>
{:else if !account || account.signed_in === null}
  <p class="small muted">Portable couldn't see how much is left, so it only uses this when you ask it to.</p>
{:else if !account.limits.length}
  <p class="small muted">It doesn't say how much is left.</p>
{:else}
  <div class="limits small muted">
    {#each account.limits as l (l.name)}
      <span>{l.name}</span>
      <span class="bar" role="meter" aria-label="{l.name} left" aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(100 - l.used)}><span style:width="{100 - l.used}%"></span></span>
      <span>{Math.round(100 - l.used)}% left{#if l.resets && l.used}, resets {resets(l.resets)}{/if}</span>
    {/each}
  </div>
{/if}

<style>
  .limits { display: grid; grid-template-columns: max-content 96px minmax(0, 1fr); align-items: center; gap: 2px 12px; }
  .bar { height: 4px; border-radius: 2px; background: var(--line); overflow: hidden; }
  .bar > span { display: block; height: 100%; background: var(--muted); }
  @media (max-width: 560px) { .limits { grid-template-columns: max-content 1fr; } .limits > .bar { display: none; } }
</style>
