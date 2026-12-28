<script lang="ts">
  import { api, type App } from "../lib/api.svelte";
  import { ALL, memories, router } from "../lib/router.svelte";
  import Icon from "../ui/Icon.svelte";
  import Page from "../ui/Page.svelte";

  let apps = $state.raw<App[]>([]);
  let tidiers = $state.raw<string[]>([]);
  $effect(() => {
    api.apps().then((r) => (apps = r.apps), () => {});
    api.ais().then((r) => (tidiers = r.chosen.map((c) => c.name)), () => {});
  });
  const names = $derived(new Intl.ListFormat().format(apps.map((a) => a.name)));
</script>

<Page title="Welcome to Portable" intro="Tell one AI app something, and the others will know it too. Your memories are kept encrypted on this computer.">
  <ol>
    <li class={{ done: apps.length }}>
      <span class="step">{#if apps.length}<Icon name="check" />{:else}1{/if}</span>
      <div>
        <h2>Connect your AI apps</h2>
        {#if apps.length}
          <p class="muted">{names} {apps.length === 1 ? "is" : "are"} connected. <a href="#/apps">Connect another</a></p>
        {:else}
          <p class="muted">Portable finds the ones on this computer and sets them up for you.</p>
          <a class="button primary" href="#/apps">Connect an app</a>
        {/if}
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
    <p class="tidy muted">About once a day, Portable has {new Intl.ListFormat(undefined, { type: "disjunction" }).format(tidiers)} tidy your memories, using a little of your plan. You can undo any change, or <a href={memories(ALL, "dreaming")}>turn it off</a>.</p>
  {/if}
</Page>

<style>
  .tidy { margin-top: 40px; padding-top: 16px; border-top: 1px solid var(--line); }
  ol { display: grid; gap: 32px; margin: 40px 0 0; padding: 0; list-style: none; }
  li { display: grid; grid-template-columns: 32px 1fr; gap: 16px; }
  li > div { display: grid; gap: 8px; justify-items: start; padding-top: 4px; }
  .step { display: grid; place-items: center; width: 32px; height: 32px; border: 1px solid var(--control); border-radius: 6px; font-weight: 650; }
  .done .step { border-color: transparent; background: var(--selected); }
  .say { padding: 10px 14px; border-radius: 6px; background: var(--chrome); font-size: 17px; line-height: 24px; }
</style>
