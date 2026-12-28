<script lang="ts">
  import { Action } from "../lib/action.svelte";
  import { api, type Ais, type Dream, type DreamItem, type Dreaming } from "../lib/api.svelte";
  import { focusOn } from "../lib/focus";
  import { ago, exact } from "../lib/format";
  import { ALL, memories, type Scope } from "../lib/router.svelte";
  import Notice from "../ui/Notice.svelte";
  import Page from "../ui/Page.svelte";
  import Change from "./Change.svelte";
  import { outcome } from "./outcome";

  let { status, scope, changed }: { status: Dreaming | null; scope: Scope; changed: () => Promise<void> } = $props();

  let ai = $state.raw<Ais | null>(null);
  let dreams = $state.raw<Dream[] | null>(null);
  let answers = $state<Record<number, string>>({});
  const loading = new Action();
  const action = new Action();

  const running = $derived(status?.running ?? false);
  const questions = $derived(dreams?.flatMap((d) => d.items.filter((i) => i.open)) ?? []);
  const names = $derived(new Intl.ListFormat(undefined, { type: "disjunction" }).format(ai?.chosen.map((c) => c.name) ?? []));

  const load = () => loading.run(async () => void ([ai, dreams] = await Promise.all([api.ais(), api.dreams()])));
  // Again whenever one ends, however it was started.
  $effect(() => {
    if (!running) load();
  });
  $effect(() => {
    if (!running) return;
    const timer = setInterval(changed, 1000);
    return () => clearInterval(timer);
  });

  /** Runs something that changes what is shown here. */
  async function act(work: () => Promise<unknown>) {
    const worked = await action.run(work);
    await changed();
    dreams = await api.dreams().catch(() => dreams);
    return worked;
  }

  async function answer(question: DreamItem, text: string) {
    if (await act(() => api.answerDream(question.number, text))) focusOn(".question input, main h1");
  }
  async function undo(item: DreamItem) {
    if (await act(() => api.undoDream(item.number))) focusOn(`#change-${item.number}`);
  }
</script>

<Page title="Dreaming" back={memories(scope)} intro="While you're away, an AI can tidy your memories: join up duplicates, clear out clutter and make things easier to find. You can undo anything it does.">
  {#if action.error || (loading.error && !dreams)}
    <p class="error" role="alert">{action.error || loading.error}</p>
  {/if}

  {#if running}
    <section><Notice tone="done" role="status"><p><strong>Reading your memories.</strong> This can take a few minutes. You can leave this page.</p></Notice></section>
  {/if}

  {#if questions.length}
    <section aria-label="Questions">
      <h2>Only you know</h2>
      {#each questions as q (q.number)}
        <Notice tone="ask">
          <form
            class="question"
            onsubmit={(e) => {
              e.preventDefault();
              answer(q, answers[q.number] ?? "");
            }}
          >
            <p><strong>{q.text}</strong></p>
            <p class="small">About {#each q.memories as m, i (m.id)}{i ? ", " : ""}<a href={memories(m.deleted ? { kind: "deleted" } : ALL, m.id)}>{m.title}</a>{/each}</p>
            <div class="row answer">
              <input aria-label="Your answer" bind:value={answers[q.number]} required maxlength="1000" />
              <button class="primary">Answer</button>
              <button type="button" class="quiet" onclick={() => answer(q, "")}>Skip</button>
            </div>
          </form>
        </Notice>
      {/each}
    </section>
  {/if}
  {#if status?.answered}
    <p class="muted answered">Your {status.answered === 1 ? "answer" : "answers"} will be used the next time it dreams.</p>
  {/if}

  {#if dreams && !dreams.length && !running}
    <section>
      <h2>For example</h2>
      <div class="example">
        <div><p class="muted small">Before</p><p>“User's coffee: drinks flat whites”</p><p>“Coffee order: oat milk, no sugar”</p></div>
        <div><p class="muted small">After</p><p>“Coffee order: flat white with oat milk, no sugar”</p></div>
      </div>
    </section>
  {/if}

  {#if ai && !ai.chosen.length}
    <section>
      <h2>It needs an AI</h2>
      <p>Portable uses Claude Code or Codex if you have one of them, and found neither. You can also add a local model or an online service.</p>
      <div><a class="button primary" href="#/settings">Add an AI</a></div>
    </section>
  {:else if ai}
    <section>
      <div class="row">
        <button class={{ primary: !dreams?.length }} disabled={running || action.busy} onclick={() => act(api.dream)}>{running ? "Dreaming…" : "Dream now"}</button>
        <span class="muted">with {names}. <a href="#/settings">Change</a></span>
      </div>
      <div>
        <label class="check">
          <input type="checkbox" checked={status?.automatic} onchange={(e) => act(() => api.automatic(e.currentTarget.checked))} />
          Dream automatically
        </label>
        <p class="small muted hint">At most once a day, when enough has changed and your apps have gone quiet. Your memories are sent to the AI that does it.</p>
      </div>
    </section>
  {/if}

  {#each dreams ?? [] as d (d.id)}
    {let done = $derived(d.items.filter((i) => !i.open))}
    {let easier = $derived(done.filter((i) => i.kind === "keywords"))}
    {#if done.length || d.error || !d.items.length}
      <section class="dream">
        <header>
          <h2>{outcome(d)}</h2>
          <p class="small muted" title={exact(d.created_at)}>{d.ai ? `By ${d.ai}, ${ago(d.created_at)}` : exact(d.created_at)}</p>
        </header>
        {#if d.error}<p class="error">{d.error}</p>{/if}
        {#if done.length > easier.length}
          <ul class="rows">
            {#each done.filter((i) => i.kind !== "keywords") as i (i.number)}<Change item={i} {undo} />{/each}
          </ul>
        {/if}
        <!-- Often every memory at first, and rarely worth a look. -->
        {#if easier.length}
          <details>
            <summary>Made {easier.length === 1 ? "a memory" : `${easier.length} memories`} easier to find</summary>
            <ul class="rows">{#each easier as i (i.number)}<Change item={i} {undo} />{/each}</ul>
          </details>
        {/if}
      </section>
    {/if}
  {/each}
</Page>

<style>
  .question { display: grid; gap: 8px; }
  .answer { flex-wrap: nowrap; }
  .answer input { color: var(--ink); }
  .question .quiet:hover { background: #0001; }
  .question .quiet { color: inherit; }
  .answered { margin-top: 12px; }
  .hint { margin: 2px 0 0 24px; }
  .example { display: grid; grid-template-columns: 1fr 1fr; gap: 16px; padding: 16px; border: 1px solid var(--line); border-radius: 6px; }
  .example > div { display: grid; gap: 6px; align-content: start; }
  summary { padding: 6px 0; }
  @media (max-width: 560px) { .answer { flex-wrap: wrap; } .example { grid-template-columns: 1fr; } }
</style>
