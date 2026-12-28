<script lang="ts">
  import { Connecting } from "../apps/connecting.svelte";
  import Outcome from "../apps/Outcome.svelte";
  import { api, type App, type Found } from "../lib/api.svelte";
  import { list } from "../lib/format";
  import { ALL, memories, router } from "../lib/router.svelte";
  import Icon from "../ui/Icon.svelte";
  import Page from "../ui/Page.svelte";

  let apps = $state.raw<App[]>([]);
  let found = $state.raw<Found[]>([]);
  const connecting = new Connecting();
  let tidiers = $state.raw<string[]>([]);
  const load = () => api.apps().then((r) => void ({ apps, found } = r), () => {});
  $effect(() => {
    load();
    api.ais().then((r) => (tidiers = r.chosen.map((c) => c.name)), () => {});
  });
  const names = $derived(list(apps.map((a) => a.name)));
</script>

<Page title="Welcome to Portable" intro="Tell one AI app something, and the others will know it too. Your memories are kept encrypted on this computer.">
  <ol>
    <li class={{ done: apps.length }}>
      <span class="step">{#if apps.length}<Icon name="check" />{:else}1{/if}</span>
      <div>
        <h2>Connect your AI apps</h2>
        {#if apps.length && !connecting.done.length}
          <p class="muted">{names} {apps.length === 1 ? "is" : "are"} connected.{#if !found.length}{" "}<a href="#/apps">Connect another</a>{/if}</p>
        {/if}
        {#if found.length}
          <p class="muted">Portable found {list(found.map((f) => f.name))} on this computer. Connecting adds it to {found.length === 1 ? "that app's" : "their"} settings and instructions. You can undo that at any time.</p>
          <div class="actions">
            <button class="primary" disabled={!!connecting.at} onclick={() => connecting.run(found, load)}>
              {connecting.at ? "Connecting…" : found.length > 1 ? "Connect all" : `Connect ${found[0]!.name}`}
            </button>
            <a href="#/apps">{found.length > 1 ? "Choose which" : "Connect another"}</a>
          </div>
        {:else if !apps.length}
          <p class="muted">Any app that supports MCP can share your memories.</p>
          <a class="button primary" href="#/apps">Connect an app</a>
        {/if}
        <Outcome {connecting} />
      </div>
    </li>
    <li>
      <span class="step">2</span>
      <div>
        <h2>Tell one something worth remembering</h2>
        <p class="muted">Start a new chat and say it in your own words:</p>
        <p class="say">Remember that I prefer short answers.</p>
      </div>
    </li>
    <li>
      <span class="step">3</span>
      <div>
        <h2>See it here</h2>
        <p class="muted">No memories yet. They appear on this page as your apps save them, and you can change or delete any of them.</p>
        <button onclick={() => router.go(ALL, "new")}><Icon name="plus" /> Write one yourself</button>
      </div>
    </li>
  </ol>
  {#if tidiers.length}
    <p class="tidy muted">About once a day, Portable has {list(tidiers, "disjunction")} tidy your memories, using a little of your plan. You can undo any change, or <a href={memories(ALL, "dreaming")}>turn it off</a>.</p>
  {/if}
</Page>

<style>
  .tidy { margin-top: 40px; padding-top: 16px; border-top: 1px solid var(--line); }
  ol { display: grid; gap: 32px; margin: 40px 0 0; padding: 0; list-style: none; }
  li { display: grid; grid-template-columns: 32px 1fr; gap: 16px; }
  li > div { display: grid; gap: 8px; justify-items: start; padding-top: 4px; }
  .actions { display: flex; flex-wrap: wrap; gap: 16px; align-items: center; }
  .step { display: grid; place-items: center; width: 32px; height: 32px; border: 1px solid var(--control); border-radius: 6px; font-weight: 650; }
  .done .step { border-color: transparent; background: var(--selected); }
  .say { padding: 10px 14px; border-radius: 6px; background: var(--chrome); font-size: 17px; line-height: 24px; }
</style>
