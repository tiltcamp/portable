<script lang="ts">
  import { untrack } from "svelte";
  import { api, message, session, signIn, type Dreaming, type ListInput, type Listing } from "./lib/api.svelte";
  import { focusOn } from "./lib/focus";
  import { projectName } from "./lib/format";
  import { ALL, memories, router, type Area } from "./lib/router.svelte";
  import Apps from "./apps/Apps.svelte";
  import DreamingPage from "./memory/Dreaming.svelte";
  import Home from "./memory/Home.svelte";
  import List from "./memory/List.svelte";
  import Reader from "./memory/Reader.svelte";
  import Welcome from "./memory/Welcome.svelte";
  import Settings from "./settings/Settings.svelte";
  import SignIn from "./SignIn.svelte";
  import Tools from "./tools/Tools.svelte";
  import Icon, { type IconName } from "./ui/Icon.svelte";
  import Update from "./Update.svelte";

  const AREAS: { area: Area; name: string; icon: IconName; href: string }[] = [
    { area: "memory", name: "Memory", icon: "library", href: memories(ALL) },
    { area: "tools", name: "Tools", icon: "wrench", href: "#/tools" },
    { area: "apps", name: "Apps", icon: "blocks", href: "#/apps" },
    { area: "settings", name: "Settings", icon: "settings", href: "#/settings" },
  ];
  const PAGE = 100;

  let listing = $state.raw<Listing | null>(null);
  let dreaming = $state.raw<Dreaming | null>(null);
  let limit = $state(PAGE);
  let error = $state("");
  let signingIn = $state(false);

  const route = $derived(router.route);
  const scope = $derived(route.scope);
  const key = $derived(memories(scope));
  const questions = $derived(dreaming?.questions ?? 0);
  // Until there is something to list, say how to begin.
  const fresh = $derived(scope.kind === "all" && listing?.all === 0 && !listing.deleted && !route.open);

  // `portable open` lands here with a single-use code.
  async function redeem() {
    const code = /^#code=([0-9a-f]+)$/.exec(location.hash)?.[1];
    if (!code) return;
    history.replaceState(null, "", memories(ALL));
    router.go(ALL);
    signingIn = true;
    await signIn(code).catch(() => {});
    signingIn = false;
  }
  redeem();

  let latest = 0;
  async function refresh() {
    const s = router.route.scope;
    const input: ListInput = s.kind === "project" ? { project: s.name } : { filter: s.kind };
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

  // An open memory names the page itself.
  $effect(() => {
    if (route.open && route.open !== "new" && route.open !== "dreaming") return;
    const name =
      route.area !== "memory" ? AREAS.find((a) => a.area === route.area)!.name
      : route.open === "dreaming" ? "Dreaming"
      : route.open ? "New memory"
      : scope.kind === "project" ? projectName(scope.name)
      : scope.kind === "deleted" ? "Deleted" : "Memory";
    document.title = `${name} · Portable`;
  });
</script>

<svelte:window onhashchange={redeem} />

{#if !session.token}
  <SignIn busy={signingIn} />
{:else}
  <div class="shell">
    <button class="skip primary" onclick={() => focusOn("main h1, main textarea, main")}>Skip to content</button>
    {#if session.offline}
      <p class="offline" role="status">Portable isn't running. Trying again…</p>
    {/if}
    <nav aria-label="Portable">
      <div class="brand"><img src="/icon.svg" alt="" width="24" height="24" /> Portable</div>
      {#each AREAS as a (a.area)}
        <a href={a.href} aria-current={a.area === route.area ? "page" : undefined}>
          <Icon name={a.icon} />
          <span>{a.name}</span>
          {#if a.area === "memory" && questions}
            <span class="badge" title={questions === 1 ? "1 question for you" : `${questions} questions for you`}>{questions}</span>
          {/if}
        </a>
      {/each}
    </nav>

    {#if route.area === "memory" && !fresh}
      <div class={["memory", route.open && "open"]}>
        <List {listing} {dreaming} {error} {scope} open={route.open} retry={refresh} more={() => (limit += PAGE)} />
        <main tabindex="-1">
          {#if route.open === "dreaming"}
            <DreamingPage status={dreaming} {scope} changed={refresh} />
          {:else if route.open}
            {#key route.open}
              <Reader id={route.open} {scope} {listing} changed={refresh} />
            {/key}
          {:else}
            <Home {questions} />
          {/if}
        </main>
      </div>
    {:else}
      <main tabindex="-1">
        {#if route.area === "tools"}<Tools />
        {:else if route.area === "apps"}<Apps />
        {:else if route.area === "settings"}<Settings />
        {:else}<Welcome />{/if}
      </main>
    {/if}
    <Update />
  </div>
{/if}

<style>
  .shell { display: grid; grid-template: "offline offline" auto "nav content" minmax(0, 1fr) / 200px minmax(0, 1fr); height: 100%; }
  .skip { position: fixed; z-index: 10; top: 8px; left: 8px; }
  .skip:not(:focus) { translate: 0 -80px; }
  .offline { grid-area: offline; padding: 6px 16px; background: var(--ink); color: var(--surface); text-align: center; }
  nav { grid-area: nav; display: flex; flex-direction: column; gap: 2px; padding: 16px 12px; }
  .brand { display: flex; align-items: center; gap: 8px; padding: 0 8px 20px; font-size: 17px; font-weight: 650; }
  nav a {
    display: flex; align-items: center; gap: 10px; min-height: 36px; padding: 0 10px; border-radius: 6px; color: var(--ink);
    text-decoration: none; transition: background 120ms;
  }
  nav a:hover { background: var(--hover); }
  nav a[aria-current] { background: var(--selected); font-weight: 600; }
  .badge {
    min-width: 20px; margin-left: auto; padding: 0 5px; border-radius: 6px; background: var(--ask); color: var(--on-ask);
    font-size: 13px; line-height: 20px; font-weight: 650; text-align: center;
  }
  main { min-width: 0; min-height: 0; background: var(--surface); overflow-y: auto; }
  main:focus { outline: none; }
  .shell > main, .memory { grid-area: content; border-left: 1px solid var(--line); }
  .memory { display: grid; grid-template-columns: 340px minmax(0, 1fr); min-height: 0; }
  .memory > main { container-type: inline-size; border-left: 1px solid var(--line); }

  /* Not enough room for the names beside the icons. */
  @media (max-width: 1100px) {
    .shell { grid-template-columns: 84px minmax(0, 1fr); }
    .brand { justify-content: center; padding: 0 0 16px; font-size: 0; gap: 0; }
    nav { padding: 16px 6px; gap: 4px; }
    nav a { position: relative; flex-direction: column; justify-content: center; gap: 3px; min-height: 52px; padding: 6px 2px; font-size: 13px; line-height: 16px; }
    .badge { position: absolute; top: 2px; right: 12px; min-width: 18px; line-height: 18px; }
    .memory { grid-template-columns: 300px minmax(0, 1fr); }
  }
  @media (max-width: 860px) {
    .shell { grid-template: "offline" auto "content" minmax(0, 1fr) "nav" auto / minmax(0, 1fr); }
    .brand { display: none; }
    nav { flex-direction: row; padding: 4px 8px max(4px, env(safe-area-inset-bottom)); border-top: 1px solid var(--line); }
    nav a { flex: 1; min-width: 0; }
    .badge { right: calc(50% - 26px); }
    .shell > main, .memory, .memory > main { container-type: inline-size; border-left: 0; }
    .memory { grid-template-columns: minmax(0, 1fr); }
    .memory:not(.open) > main, .memory.open > :global(.list) { display: none; }
  }
</style>
