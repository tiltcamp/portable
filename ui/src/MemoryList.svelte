<script lang="ts">
  import { api, message, type Entry, type Hit, type Listing } from "./lib/api.svelte";
  import { drafts } from "./lib/drafts.svelte";
  import { ago, projectName } from "./lib/format";
  import { href, router, type Section } from "./lib/router.svelte";

  let { listing, error, section, open, more }: {
    listing: Listing | null;
    error: string;
    section: Section;
    open: string | null;
    more: () => void;
  } = $props();

  let query = $state("");
  let hits = $state.raw<Hit[] | null>(null);
  let searchError = $state("");
  let input = $state<HTMLInputElement>();

  const deleted = $derived(section.kind === "deleted");
  const term = $derived(deleted ? "" : query.trim());

  // Re-runs on each keystroke, and when the listing changes underneath.
  $effect(() => {
    const q = term;
    void listing;
    if (!q) {
      hits = null;
      searchError = "";
      return;
    }
    let stale = false;
    const timer = setTimeout(async () => {
      try {
        const found = await api.search(q);
        if (!stale) [hits, searchError] = [found, ""];
      } catch (e) {
        if (!stale) [hits, searchError] = [[], message(e)];
      }
    }, 120);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  });

  const entries = $derived<(Entry & { snippet?: string })[]>(
    term ? (hits ?? []) : (listing?.memories ?? []),
  );
  const loading = $derived(term ? hits === null : !listing || listing.total < 0);
  const problem = $derived(term ? searchError : error);

  // With nothing saved yet, what to suggest depends on whether an app could.
  const nothingYet = $derived(listing?.all === 0);
  let connected = $state<boolean>();
  $effect(() => {
    if (!nothingYet) return;
    api.clients().then(
      (clients) => (connected = clients.some((c) => !c.revoked_at)),
      () => (connected = false),
    );
  });

  function shortcut(e: KeyboardEvent) {
    const typing = e.target instanceof HTMLElement && e.target.closest("input, textarea, dialog");
    if (e.key === "/" && !typing && input) {
      e.preventDefault();
      input.focus();
    }
  }
</script>

<svelte:window onkeydown={shortcut} />

<section class="list" aria-label="Memories">
  <header>
    {#if deleted}
      <p class="muted small">Restore a memory, or erase it for good.</p>
    {:else}
      <input type="search" bind:this={input} bind:value={query} placeholder="Search all memories" aria-label="Search all memories" />
      <button onclick={() => router.go(section, "new")}>New</button>
    {/if}
  </header>

  <div class="scroll">
    {#if problem}
      <p class="empty error" role="alert">{problem}</p>
    {:else if !entries.length && !loading}
      <div class="empty">
        {#if term}No memories match “{term}”.
        {:else if deleted}Nothing here.
        {:else if nothingYet}
          <p>No memories yet.</p>
          {#if connected}
            <p>Tell one of your AI apps something worth keeping, such as “Remember that I prefer short answers.”</p>
          {:else if connected === false}
            <p>Connect an app, then tell it something worth remembering.</p>
            <p><a href={href({ kind: "settings", tab: "apps" })}>Connect an app</a></p>
          {/if}
        {:else}No memories here.{/if}
      </div>
    {/if}
    <ul>
      {#each entries as m (m.id)}
        <li>
          <a href={href(section, m.id)} aria-current={m.id === open ? "true" : undefined}>
            <span class="top">
              <strong>{m.title}</strong>
              <time datetime={m.updated_at}>{drafts.has(m.id) ? "Unsaved" : ago(m.updated_at)}</time>
            </span>
            <span class="summary">{term ? m.snippet || m.summary : m.summary}</span>
            {#if m.pinned}<span class="tag">Pinned</span>{/if}
            {#if m.project && section.kind !== "project"}
              <span class="tag">{projectName(m.project)}</span>
            {/if}
          </a>
        </li>
      {/each}
    </ul>
    {#if !term && listing && listing.total > entries.length && entries.length}
      <div class="empty"><button onclick={more}>Show more</button></div>
    {/if}
  </div>
</section>

<style>
  .list { display: flex; flex-direction: column; min-height: 0; background: var(--panel); border-left: 1px solid var(--line); }
  header { display: flex; align-items: center; gap: 8px; min-height: 57px; padding: 10px 12px; border-bottom: 1px solid var(--line); }
  .scroll { overflow-y: auto; flex: 1; }
  .empty p + p { margin-top: 12px; }
  ul { margin: 0; padding: 6px; list-style: none; }
  li a { display: block; padding: 10px 12px; border-radius: 8px; color: inherit; text-decoration: none; }
  li a:hover { background: var(--hover); }
  li a[aria-current] { background: var(--tint); }
  .top { display: flex; justify-content: space-between; align-items: baseline; gap: 10px; }
  strong { font-weight: 600; overflow-wrap: anywhere; }
  time { flex: none; font-size: 12px; color: var(--muted); }
  .summary { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; color: var(--muted); font-size: 13px; overflow-wrap: anywhere; }
  .tag { display: inline-block; margin-top: 5px; }
</style>
