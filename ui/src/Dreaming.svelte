<script lang="ts">
  import { api, message, type Dream, type DreamItem, type Dreaming, type Providers } from "./lib/api.svelte";
  import { ago, exact } from "./lib/format";
  import { href } from "./lib/router.svelte";
  import AiPicker from "./AiPicker.svelte";

  let { status, changed }: { status: Dreaming | null; changed: () => Promise<void> } = $props();

  const LABELS = { merge: "Merged", rewrite: "Rewrote", remove: "Removed", keywords: "Added search words to", question: "Asked" };

  let ai = $state.raw<Providers | null>(null);
  let dreams = $state.raw<Dream[] | null>(null);
  let picking = $state(false);
  let error = $state("");
  let answers = $state<Record<number, string>>({});

  const running = $derived(status?.running ?? false);
  const questions = $derived(dreams?.flatMap((d) => d.items.filter((i) => i.open)) ?? []);
  const service = $derived(ai?.providers.find((p) => p.id === ai!.chosen?.provider)?.kind);

  /** Runs something that changes what is shown here. */
  async function act(work: () => Promise<unknown>) {
    error = "";
    try {
      await work();
    } catch (e) {
      error = message(e);
    }
    await changed();
    dreams = await api.dreams().catch(() => dreams);
  }

  async function load() {
    try {
      [ai, dreams] = await Promise.all([api.providers(), api.dreams()]);
    } catch (e) {
      error = message(e);
    }
  }
  // Again whenever one ends, however it was started.
  $effect(() => {
    if (!running) load();
  });
  $effect(() => {
    if (!running) return;
    const timer = setInterval(changed, 1000);
    return () => clearInterval(timer);
  });

  async function answer(item: DreamItem, text: string) {
    await act(() => api.answerDream(item.number, text));
  }
</script>

{#snippet memories(item: DreamItem)}
  {#each item.memories as m, i (m.id)}{i ? ", " : ""}<a href={href({ kind: m.deleted ? "deleted" : "all" }, m.id)}>{m.title}</a>{/each}
{/snippet}

{#snippet changes(items: DreamItem[])}
  {#if items.length}
    <ul>
      {#each items as i (i.number)}
        <li class={{ undone: i.undone }}>
          <div>
            <p><strong>{LABELS[i.kind]}</strong> {@render memories(i)}</p>
            <p class="small muted">{i.text}{#if i.answer}{" "}You said: “{i.answer}”{/if}</p>
          </div>
          {#if i.undone}
            <span class="small muted">Undone</span>
          {:else if i.kind !== "question"}
            <button class="quiet" aria-label="Undo: {i.text}" onclick={() => act(() => api.undoDream(i.number))}>Undo</button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
{/snippet}

<!-- Often every memory at first, and rarely worth a look. -->
{#snippet found(items: DreamItem[])}
  {#if items.length}
    <details>
      <summary>Made {items.length === 1 ? "a memory" : `${items.length} memories`} easier to find</summary>
      {@render changes(items)}
    </details>
  {/if}
{/snippet}

<div class="page">
  <h1>Dreaming</h1>
  <p class="muted">While you're away, an AI can tidy your memories: join up duplicates, clear out clutter and make things easier to find. You can undo anything it does.</p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#if ai && (picking || !ai.chosen)}
    <section>
      <AiPicker
        {ai}
        done={async () => {
          await load();
          picking = false;
        }}
        cancel={ai.chosen ? () => (picking = false) : undefined}
      />
    </section>
  {:else if ai?.chosen}
    <section>
      <div class="row">
        <button class="primary" disabled={running} onclick={() => act(api.dream)}>{running ? "Dreaming…" : "Dream now"}</button>
        <span class="muted">
          with {ai.chosen.name}{service === "local" ? ", on this computer" : ""}
          <button class="quiet" disabled={running} onclick={() => (picking = true)}>Change</button>
        </span>
      </div>
      <label class="row">
        <input type="checkbox" checked={status?.automatic} onchange={(e) => act(() => api.automatic(e.currentTarget.checked))} />
        Dream automatically
      </label>
      <p class="small muted">At most once a day, when enough has changed and your apps have gone quiet.</p>
    </section>
  {/if}

  {#if questions.length}
    <section aria-label="Questions">
      <h2>Only you know</h2>
      {#each questions as q (q.number)}
        <form
          class="notice"
          onsubmit={(e) => {
            e.preventDefault();
            answer(q, answers[q.number] ?? "");
          }}
        >
          <p><strong>{q.text}</strong></p>
          <p class="small">About {@render memories(q)}</p>
          <div class="row answer">
            <input aria-label="Your answer" bind:value={answers[q.number]} required maxlength="1000" />
            <button class="primary">Answer</button>
            <button type="button" class="quiet" onclick={() => answer(q, "")}>Dismiss</button>
          </div>
        </form>
      {/each}
    </section>
  {/if}
  {#if status?.answered}
    <p class="small muted answered">Your {status.answered === 1 ? "answer" : "answers"} will be used the next time it dreams.</p>
  {/if}

  {#each dreams ?? [] as d (d.id)}
    {#if d.items.some((i) => !i.open) || d.error || !d.items.length}
      <section class="dream">
        <h2>{exact(d.at)} <span class="small muted" title={exact(d.at)}>{ago(d.at)}, by {d.thinker}</span></h2>
        {#if d.error}
          <p class="error">It didn't finish. {d.error}</p>
        {:else if !d.items.length}
          <p class="muted">Nothing needed tidying.</p>
        {/if}
        {@render changes(d.items.filter((i) => !i.open && i.kind !== "keywords"))}
        {@render found(d.items.filter((i) => i.kind === "keywords"))}
      </section>
    {/if}
  {/each}
</div>

<style>
  .page { max-width: 680px; margin: 0 auto; padding: 40px 32px 80px; }
  h1 { font: 600 28px/1.25 var(--prose); margin-bottom: 4px; }
  h2 { font-size: 16px; }
  section { display: grid; gap: 14px; margin-top: 32px; }
  section > .small { margin-top: -10px; }
  .notice { display: grid; gap: 8px; }
  .answer { flex-wrap: nowrap; }
  .answered { margin-top: 14px; }
  .dream { gap: 6px; }
  h2 .small { font-weight: 400; margin-left: 4px; }
  ul { margin: 0; padding: 0; list-style: none; border-top: 1px solid var(--line); }
  li { display: flex; justify-content: space-between; align-items: center; gap: 12px; padding: 10px 0; border-bottom: 1px solid var(--line); overflow-wrap: anywhere; }
  summary { padding: 8px 0; cursor: pointer; }
  .undone > div { opacity: 0.55; }
  @media (max-width: 860px) { .page { padding: 20px 20px 60px; } }
</style>
