<script lang="ts">
  import { untrack } from "svelte";
  import { api, message, session, signIn, type Dreaming, type ListInput, type Listing } from "./lib/api.svelte";
  import { projectName } from "./lib/format";
  import { href, router, type Section } from "./lib/router.svelte";
  import Settings from "./Settings.svelte";
  import DreamingPage from "./Dreaming.svelte";
  import MemoryList from "./MemoryList.svelte";
  import MemoryView from "./MemoryView.svelte";
  import SignIn from "./SignIn.svelte";
  import Update from "./Update.svelte";

  const PAGE = 100;

  let listing = $state.raw<Listing | null>(null);
  let dreaming = $state.raw<Dreaming | null>(null);
  let limit = $state(PAGE);
  let error = $state("");
  let signingIn = $state(false);

  const route = $derived(router.route);
  const section = $derived(route.section);
  const key = $derived(href(section));
  const wide = $derived(section.kind === "settings" || section.kind === "dreaming");

  // `portable open` lands here with a single-use code.
  async function redeem() {
    const code = /^#code=([0-9a-f]+)$/.exec(location.hash)?.[1];
    if (!code) return;
    history.replaceState(null, "", "#/all");
    router.go({ kind: "all" });
    signingIn = true;
    await signIn(code).catch(() => {});
    signingIn = false;
  }
  redeem();

  let latest = 0;
  async function refresh() {
    const s = router.route.section;
    const input: ListInput =
      s.kind === "project" ? { project: s.name } : { filter: s.kind === "settings" || s.kind === "dreaming" ? "all" : s.kind };
    const request = ++latest;
    try {
      const [result, state] = await Promise.all([api.list(input, limit), api.dreaming()]);
      if (request !== latest) return;
      dreaming = state;
      listing = result;
      error = "";
    } catch (e) {
      if (request === latest) error = message(e);
    }
  }

  let shown = "";
  $effect(() => {
    if (shown !== key) {
      shown = key;
      limit = PAGE;
      const old = untrack(() => listing);
      listing = old && { ...old, memories: [], total: -1 };
    }
    void limit;
    if (session.token) refresh();
  });

  // Agents write in the background, so keep up while the page is visible.
  $effect(() => {
    const tick = () => {
      if (session.token && document.visibilityState === "visible") refresh();
    };
    const timer = setInterval(tick, 5000);
    addEventListener("focus", tick);
    return () => {
      clearInterval(timer);
      removeEventListener("focus", tick);
    };
  });

  const links = $derived<{ section: Section; label: string; count?: number }[]>([
    { section: { kind: "all" }, label: "All memories", count: listing?.all },
    { section: { kind: "general" }, label: "General", count: listing?.general },
  ]);
</script>

<svelte:window onhashchange={redeem} />

{#snippet link(target: Section, label: string, count?: number, title?: string)}
  <a href={href(target)} {title} aria-current={href(target) === key || (target.kind === "settings" && section.kind === "settings") ? "page" : undefined}>
    <span>{label}</span>
    {#if count}<span class="count">{count}</span>{/if}
  </a>
{/snippet}

{#if !session.token}
  <SignIn busy={signingIn} />
{:else}
  <div class={["shell", (route.open || wide) && "detail"]}>
    <nav aria-label="Sections">
      <div class="brand"><img src="/icon.svg" alt="" width="22" height="22" /> Portable</div>
      {#each links as l (l.label)}{@render link(l.section, l.label, l.count)}{/each}
      {#if listing?.projects.length}
        <h2>Projects</h2>
        {#each listing.projects as p (p.name)}
          {@render link({ kind: "project", name: p.name }, projectName(p.name), p.count, p.name)}
        {/each}
      {/if}
      <div class="spacer"></div>
      {@render link({ kind: "deleted" }, "Deleted", listing?.deleted)}
      {@render link({ kind: "dreaming" }, "Dreaming", dreaming?.questions)}
      {@render link({ kind: "settings", tab: "apps" }, "Settings")}
    </nav>

    {#if section.kind === "settings"}
      <main class="wide"><Settings tab={section.tab} /></main>
    {:else if section.kind === "dreaming"}
      <main class="wide"><DreamingPage status={dreaming} changed={refresh} /></main>
    {:else}
      <MemoryList {listing} {error} {section} open={route.open} more={() => (limit += PAGE)} />
      <main>
        <a class="back" href={href(section)}>‹ Back</a>
        {#if route.open}
          {#key route.open}
            <MemoryView id={route.open} {section} {listing} changed={refresh} />
          {/key}
        {:else}
          <div class="empty">
            {listing?.all === 0 ? "Memories you open will appear here." : "Choose a memory to read it."}
          </div>
        {/if}
      </main>
    {/if}
    <Update />
    {#if session.offline}
      <div class="offline notice" role="status">Portable isn't running. Trying again…</div>
    {/if}
  </div>
{/if}

<style>
  .shell { display: grid; grid-template-columns: 220px 320px minmax(0, 1fr); height: 100%; }
  nav { display: flex; flex-direction: column; gap: 1px; padding: 16px 10px; overflow-y: auto; }
  .brand { display: flex; align-items: center; gap: 8px; padding: 0 10px 14px; font-size: 16px; font-weight: 650; }
  nav h2 { padding: 16px 10px 4px; font-size: 12px; font-weight: 550; color: var(--muted); }
  nav a {
    display: flex; flex: none; justify-content: space-between; gap: 8px; padding: 6px 10px;
    border-radius: 7px; color: inherit; text-decoration: none;
  }
  nav a span:first-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  nav a:hover { background: var(--hover); }
  nav a[aria-current] { background: var(--tint); color: var(--accent); font-weight: 550; }
  .count { color: var(--muted); font-variant-numeric: tabular-nums; font-weight: 400; }
  .spacer { flex: 1; min-height: 16px; }
  main { background: var(--page); overflow-y: auto; border-left: 1px solid var(--line); }
  .wide { grid-column: 2 / -1; }
  .back { display: none; }
  .offline { position: fixed; bottom: 16px; left: 50%; translate: -50%; box-shadow: 0 4px 20px #0003; }

  @media (max-width: 860px) {
    .shell { grid-template-columns: minmax(0, 1fr); grid-template-rows: auto minmax(0, 1fr); }
    nav { flex-direction: row; padding: 8px; overflow-x: auto; }
    .brand, nav h2, .spacer { display: none; }
    nav a { max-width: 200px; }
    main { border: 0; border-top: 1px solid var(--line); }
    .wide { grid-column: auto; }
    .shell:not(.detail) main { display: none; }
    .shell.detail > :global(.list) { display: none; }
    .back { display: inline-block; padding: 14px 20px 0; text-decoration: none; }
  }
</style>
