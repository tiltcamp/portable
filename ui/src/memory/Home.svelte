<script lang="ts">
  import { api, type App, type Dream } from "../lib/api.svelte";
  import { ago, exact } from "../lib/format";
  import { ALL, memories } from "../lib/router.svelte";
  import { outcome } from "./outcome";
  import Notice from "../ui/Notice.svelte";
  import Page from "../ui/Page.svelte";
  import SourceMark from "../ui/SourceMark.svelte";

  let { questions }: { questions: number } = $props();

  let apps = $state.raw<App[] | null>(null);
  let dream = $state.raw<Dream | null>(null);
  $effect(() => {
    api.apps().then((r) => (apps = r.apps), () => {});
    api.dreams(1).then((d) => (dream = d[0] ?? null), () => {});
  });
</script>

<Page title="Your memories" intro="What your AI apps know about you. Choose one to read or change it.">
  {#if questions}
    <section>
      <Notice tone="ask">
        <p><strong>{questions === 1 ? "There's something" : `There are ${questions} things`} only you know.</strong> <a href={memories(ALL, "dreaming")}>{questions === 1 ? "Answer the question" : "Answer the questions"}</a></p>
      </Notice>
    </section>
  {/if}
  {#if apps}
    <section>
      <h2>Who uses them</h2>
      <ul class="rows">
        {#each apps as a (a.id)}
          <li>
            <SourceMark name={a.name} />
            <span class="about">{a.name}</span>
            <span class="muted small" title={a.last_used_at ? exact(a.last_used_at) : undefined}>{a.last_used_at ? ago(a.last_used_at) : "Not used yet"}</span>
          </li>
        {/each}
        {#if !apps.length}<li><a href="#/apps">Connect an app</a></li>{/if}
      </ul>
    </section>
  {/if}
  {#if dream}
    <section>
      <h2>Last tidied</h2>
      <p>{outcome(dream)} <a href={memories(ALL, "dreaming")}>See what changed</a><br /><span class="muted small" title={exact(dream.created_at)}>{dream.ai ? `By ${dream.ai}, ${ago(dream.created_at)}` : exact(dream.created_at)}</span></p>
    </section>
  {/if}
</Page>

<style>
  .rows > li { min-height: 44px; }
</style>
