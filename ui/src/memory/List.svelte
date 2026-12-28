<script lang="ts">
  import { api, message, type Dreaming, type Entry, type Hit, type Listing } from "../lib/api.svelte";
  import { drafts, unsaved } from "../lib/drafts.svelte";
  import { exact, projectName, when } from "../lib/format";
  import { ALL, memories, router, type Scope } from "../lib/router.svelte";
  import Icon from "../ui/Icon.svelte";
  import Menu from "../ui/Menu.svelte";
  import SourceMark from "../ui/SourceMark.svelte";

  let { listing, dreaming, error, scope, open, retry, more }: {
    listing: Listing | null;
    dreaming: Dreaming | null;
    error: string;
    scope: Scope;
    open: string | null;
    retry: () => void;
    more: () => void;
  } = $props();

  type Row = Entry & { snippet?: string };

  let query = $state("");
  let hits = $state.raw<Hit[] | null>(null);
  let searchError = $state("");
  let input = $state<HTMLInputElement>();

  const deleted = $derived(scope.kind === "deleted");
  const term = $derived(deleted ? "" : query.trim());
  const name = $derived(
    { all: "All memories", general: "Not tied to a project", deleted: "Deleted", project: scope.kind === "project" ? projectName(scope.name) : "" }[scope.kind],
  );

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

  const loading = $derived(term ? hits === null : !listing || listing.total < 0);
  const problem = $derived(term ? searchError : error);
  const rows = $derived<Row[]>(term ? (hits ?? []) : (listing?.memories ?? []));
  const blank = $derived(!term && !deleted ? drafts.get("new") : undefined);

  /** Search puts the best first. Otherwise they are by date, after the pinned ones. */
  const groups = $derived.by(() => {
    if (term || deleted) return [{ name: "", rows }];
    const midnight = new Date().setHours(0, 0, 0, 0);
    const found: { name: string; rows: Row[] }[] = [];
    for (const row of rows) {
      const at = Date.parse(row.updated_at);
      const group = row.pinned ? "Pinned" : at >= midnight ? "Today" : at >= midnight - 6 * 86_400_000 ? "This week" : "Earlier";
      if (found.at(-1)?.name !== group) found.push({ name: group, rows: [] });
      found.at(-1)!.rows.push(row);
    }
    return found;
  });

  function shortcut(e: KeyboardEvent) {
    const typing = e.target instanceof HTMLElement && e.target.closest("input, textarea, select, dialog");
    if (e.key === "/" && !typing && input?.checkVisibility()) {
      e.preventDefault();
      input.focus();
    }
  }

  /** Up and down go through the list, starting from the search box. */
  function arrows(e: KeyboardEvent & { currentTarget: HTMLElement }) {
    const by = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!by || (e.target as HTMLElement).closest(".menu")) return;
    const stops = [...e.currentTarget.querySelectorAll<HTMLElement>("input, li > a")];
    const next = stops[stops.indexOf(e.target as HTMLElement) + by];
    if (!next || !stops.includes(e.target as HTMLElement)) return;
    e.preventDefault();
    next.focus();
  }
</script>

<svelte:window onkeydown={shortcut} />

{#snippet option(target: Scope, label: string, count: number | undefined, close: () => void, title?: string)}
  <a href={memories(target)} {title} aria-current={memories(target) === memories(scope) ? "true" : undefined} onclick={close}>
    <span class="ellipsis">{label}</span> <span class="count muted">{count ?? ""}</span>
  </a>
{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions: only moves between the links inside -->
<section class="list" aria-label="Memories" onkeydown={arrows}>
  <header>
    <div class="row top">
      <Menu>
        {#snippet trigger()}<strong class="ellipsis">{name}</strong><Icon name="down" />{/snippet}
        {#snippet children(close)}
          {@render option(ALL, "All memories", listing?.all, close)}
          {@render option({ kind: "general" }, "Not tied to a project", listing?.general, close)}
          {#if listing?.projects.length}
            <p class="heading muted small">Projects</p>
            {#each listing.projects as p (p.name)}
              {@render option({ kind: "project", name: p.name }, projectName(p.name), p.count, close, p.name)}
            {/each}
          {/if}
          <hr />
          {@render option({ kind: "deleted" }, "Deleted", listing?.deleted, close)}
        {/snippet}
      </Menu>
      {#if !deleted}
        <button onclick={() => router.go(scope, "new")}><Icon name="plus" /> New</button>
      {/if}
    </div>
    {#if deleted}
      <p class="muted small">Restore a memory, or erase it for good.</p>
    {:else}
      <div class="search">
        <Icon name="search" />
        <input type="search" bind:this={input} bind:value={query} placeholder="Search all memories" aria-label="Search all memories" />
      </div>
      {#if term && scope.kind !== "all"}<p class="muted small">Results from all your memories</p>{/if}
    {/if}
  </header>

  <div class="scroll">
    {#if problem && !rows.length}
      <div class="empty" role="alert">
        <p><strong>{term ? "Couldn't search" : "Couldn't load"} your memories.</strong></p>
        {#if !term}<button onclick={retry}>Try again</button>{/if}
        <details class="small muted"><summary>Details</summary>{problem}</details>
      </div>
    {:else if loading}
      <ul class="waiting" aria-label="Loading">{#each { length: 6 }, i (i)}<li></li>{/each}</ul>
    {:else if !rows.length && !blank}
      <p class="empty muted">
        {#if term}No memories match “{term}”.
        {:else if deleted}Nothing here.
        {:else if listing?.all === 0}No memories yet.
        {:else}No memories here.{/if}
      </p>
    {/if}
    {#if blank}
      <h2>Unsaved</h2>
      <ul>
        <li>
          <a href={memories(scope, "new")} aria-current={open === "new" ? "true" : undefined}>
            <SourceMark name="You" />
            <span class="text"><strong>{blank.fields.title || "New memory"}</strong><span class="summary">{blank.fields.summary || blank.fields.body}</span></span>
          </a>
        </li>
      </ul>
    {/if}
    {#each groups as g (g.name)}
      {#if g.name}<h2>{g.name}</h2>{/if}
      <ul>
        {#each g.rows as m (m.id)}
          <li>
            <a href={memories(scope, m.id)} aria-current={m.id === open ? "true" : undefined}>
              <SourceMark name={m.updated_by} />
              <span class="text">
                <span class="title">
                  <strong>{m.title}</strong>
                  {#if unsaved(m.id)}<em>Unsaved</em>{:else}<time datetime={m.updated_at} title="{m.updated_by}, {exact(m.updated_at)}">{when(m.updated_at)}</time>{/if}
                </span>
                <span class="summary">{term ? m.snippet || m.summary : m.summary}</span>
                {#if m.project && scope.kind !== "project"}<span class="project ellipsis">{projectName(m.project)}</span>{/if}
              </span>
            </a>
          </li>
        {/each}
      </ul>
    {/each}
    {#if !term && listing && listing.total > rows.length && rows.length}
      <p class="empty"><button onclick={more}>Show more</button></p>
    {/if}
  </div>

  <a class="dreaming" href={memories(scope, "dreaming")} aria-current={open === "dreaming" ? "true" : undefined}>
    <SourceMark name="Dreaming" />
    <span class="text"><strong>Dreaming</strong><span class="summary">{dreaming?.running ? "Reading your memories…" : "Keeps your memories tidy"}</span></span>
    {#if dreaming?.questions}<span class="questions">{dreaming.questions === 1 ? "1 question" : `${dreaming.questions} questions`}</span>{/if}
  </a>
</section>

<style>
  .list { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  header { display: grid; gap: 8px; padding: 12px 12px 10px; border-bottom: 1px solid var(--line); }
  header > p { padding: 0 4px; }
  .top { flex-wrap: nowrap; justify-content: space-between; }
  .top :global(.menu > button) { padding: 4px 8px; font-size: 17px; }
  .heading { padding: 10px 10px 4px; }
  .count { margin-left: auto; font-variant-numeric: tabular-nums; }
  hr { width: 100%; margin: 4px 0; border: 0; border-top: 1px solid var(--line); }
  .search { position: relative; }
  .search :global(svg) { position: absolute; top: 10px; left: 10px; color: var(--muted); pointer-events: none; }
  .search input { padding-left: 34px; }
  .scroll { flex: 1; padding-bottom: 16px; overflow-y: auto; }
  h2 { padding: 16px 16px 6px; font-size: 13px; line-height: 18px; font-weight: 600; color: var(--muted); }
  ul { margin: 0; padding: 0 8px; list-style: none; }
  h2 + ul, header + .scroll > ul { padding-top: 0; }
  header + .scroll > ul:first-child { padding-top: 8px; }
  li + li { border-top: 1px solid var(--line); }
  li > a { display: grid; grid-template-columns: 22px minmax(0, 1fr); gap: 10px; padding: 10px 8px; border-radius: 6px; color: inherit; text-decoration: none; }
  li > a:hover { background: var(--hover); }
  li > a[aria-current] { background: var(--selected); }
  li > a:focus-visible { outline-offset: -2px; }
  .dreaming { display: flex; align-items: center; gap: 10px; padding: 10px 16px; border-top: 1px solid var(--line); color: inherit; text-decoration: none; }
  .dreaming:hover { background: var(--hover); }
  .dreaming[aria-current] { background: var(--selected); }
  .dreaming:focus-visible { outline-offset: -2px; }
  .questions { margin-left: auto; padding: 0 8px; border-radius: 6px; background: var(--ask); color: var(--on-ask); font-size: 13px; line-height: 22px; font-weight: 600; }
  .text { display: grid; gap: 2px; }
  .title { display: flex; justify-content: space-between; gap: 10px; }
  .title strong, .summary { display: -webkit-box; overflow: hidden; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow-wrap: anywhere; }
  time, em { flex: none; font-size: 13px; font-style: normal; color: var(--muted); }
  em { color: var(--ink); font-weight: 600; }
  .summary, .project { color: var(--muted); font-size: 13px; line-height: 18px; }
  .project { font-weight: 600; }
  .empty { display: grid; gap: 12px; justify-items: center; padding: 48px 24px; text-align: center; }
  /* Only if it takes long enough to notice. */
  .waiting { padding-top: 8px; opacity: 0; animation: show 180ms 300ms forwards; }
  .waiting li { height: 62px; }
  .waiting li::before { content: ""; display: block; height: 14px; width: 70%; translate: 40px 14px; border-radius: 4px; background: var(--selected); }
  @keyframes show { to { opacity: 1; } }
</style>
