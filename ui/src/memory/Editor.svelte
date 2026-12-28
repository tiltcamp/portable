<script lang="ts">
  import { tick, untrack } from "svelte";
  import { Action } from "../lib/action.svelte";
  import { api, ApiError, type Fields, type Memory } from "../lib/api.svelte";
  import { drafts, fieldsOf, same } from "../lib/drafts.svelte";
  import type { Scope } from "../lib/router.svelte";
  import Confirm from "../ui/Confirm.svelte";
  import Diff from "../ui/Diff.svelte";
  import Notice from "../ui/Notice.svelte";

  let { id, scope, projects, saved, cancelled }: {
    id: string;
    scope: Scope;
    projects: string[];
    saved: (m: Memory) => Promise<void>;
    cancelled: () => void;
  } = $props();

  const start = untrack(() => drafts.get(id));
  let from = $state.raw<Fields>(
    start?.from ?? { title: "", summary: "", body: "", keywords: "", project: untrack(() => (scope.kind === "project" ? scope.name : "")) },
  );
  let base = $state(start?.base ?? null);
  const fields = $state<Fields>({ ...(start?.fields ?? untrack(() => from)) });
  const action = new Action();
  let conflict = $state.raw<Memory | null>(null);
  /** What the user had written, once they have taken someone else's version. */
  let mine = $state.raw<Fields | null>(null);
  let discarding = $state(false);
  let notice = $state<HTMLElement>();
  let body: HTMLTextAreaElement;

  // Mirror edits into the shared drafts so leaving this view keeps them.
  $effect(() => {
    const copy = { ...fields };
    if (id === "new" && same(copy, from)) drafts.delete(id);
    else drafts.set(id, { base, from, fields: copy });
  });
  // Someone who asked for a blank memory is about to write in it.
  $effect(() => {
    if (id === "new") body.focus();
  });

  async function save(event?: Event) {
    event?.preventDefault();
    if (action.busy || conflict) return;
    await action.run(async () => {
      try {
        await saved(base ? await api.update(id, base, fields) : await api.create(fields));
      } catch (e) {
        if (!(e instanceof ApiError && e.current)) throw e;
        conflict = e.current;
        await tick();
        notice?.scrollIntoView({ block: "nearest" });
        notice?.focus();
      }
    });
  }

  function keepMine() {
    base = conflict!.revision;
    conflict = null;
    save();
  }

  function takeTheirs() {
    mine = { ...fields };
    from = fieldsOf(conflict!);
    Object.assign(fields, from);
    base = conflict!.revision;
    conflict = null;
    body.focus();
  }

  function takeBack() {
    Object.assign(fields, mine);
    mine = null;
    body.focus();
  }

  function shortcut(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && (e.key === "s" || e.key === "Enter")) {
      e.preventDefault();
      form.requestSubmit();
    }
  }
  let form: HTMLFormElement;
  const capital = (text: string) => text[0]!.toUpperCase() + text.slice(1);
</script>

<svelte:window onkeydown={shortcut} />

<form bind:this={form} onsubmit={save}>
  <h1>{id === "new" ? "New memory" : "Edit memory"}</h1>

  {#if conflict}
    <div bind:this={notice} tabindex="-1">
      <Notice tone="ask" role="alert">
        <p><strong>{capital(conflict.updated_by)} changed this memory while you were editing.</strong></p>
        <p class="small">Your version, compared with the one saved now:</p>
        <div class="compare"><Diff before={conflict.body} after={fields.body} /></div>
        <div class="row">
          <button type="button" onclick={keepMine}>Save mine over it</button>
          <button type="button" onclick={takeTheirs}>Use theirs</button>
          <span class="small">Theirs stays in History either way.</span>
        </div>
      </Notice>
    </div>
  {:else if mine}
    <Notice tone="done" role="status">
      <div class="row"><span>You're now editing the other version.</span><button type="button" onclick={takeBack}>Put my text back</button></div>
    </Notice>
  {/if}

  <label class="field">
    <span>Memory</span>
    <textarea bind:this={body} bind:value={fields.body} required rows="8" aria-describedby="body-hint"></textarea>
    <span id="body-hint" class="muted small">You can use **bold**, lists and links.</span>
  </label>
  <label class="field">
    <span>Title</span>
    <input bind:value={fields.title} required maxlength="120" />
  </label>
  <label class="field">
    <span>What apps see first</span>
    <input bind:value={fields.summary} required maxlength="300" aria-describedby="summary-hint" />
    <span id="summary-hint" class="muted small">One line that helps an app decide whether to read the rest.</span>
  </label>
  <label class="field">
    <span>Project</span>
    <input bind:value={fields.project} list="projects" placeholder="Not tied to a project" />
    <datalist id="projects">{#each projects as p (p)}<option value={p}></option>{/each}</datalist>
  </label>
  <details open={!!untrack(() => fields.keywords)}>
    <summary>More</summary>
    <label class="field">
      <span>Also found by</span>
      <input bind:value={fields.keywords} maxlength="300" aria-describedby="keywords-hint" />
      <span id="keywords-hint" class="muted small">Other words an app might search for, such as “drink, morning” for a coffee order.</span>
    </label>
  </details>

  <div class="row bar">
    <button class="primary" disabled={action.busy || !!conflict}>Save</button>
    <button type="button" onclick={() => (same(fields, from) ? cancelled() : (discarding = true))}>Cancel</button>
    {#if action.error}<p class="error" role="alert">{action.error}</p>{/if}
  </div>
</form>

{#if discarding}
  <Confirm title="Discard your changes?" detail="What you've written here will be lost." action="Discard" run={cancelled} close={() => (discarding = false)} />
{/if}

<style>
  form { display: grid; gap: 20px; padding-top: 24px; }
  textarea { min-height: 200px; padding: 12px 14px; font-size: 17px; line-height: 27px; resize: vertical; field-sizing: content; }
  .compare { padding: 10px 12px; border-radius: 6px; background: var(--surface); color: var(--ink); }
  details label { margin-top: 12px; }
  .bar { position: sticky; bottom: 0; margin: 0 -32px; padding: 12px 32px; border-top: 1px solid var(--line); background: var(--surface); }
  @media (max-width: 860px) { form { padding-top: 8px; } .bar { margin: 0 -16px; padding: 12px 16px; } }
</style>
