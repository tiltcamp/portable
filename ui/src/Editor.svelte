<script lang="ts">
  import { untrack } from "svelte";
  import { api, ApiError, message, type Fields, type Memory } from "./lib/api.svelte";
  import { drafts } from "./lib/drafts.svelte";
  import { router, type Section } from "./lib/router.svelte";

  let { id, section, projects, saved }: {
    id: string;
    section: Section;
    projects: string[];
    saved: (m: Memory) => Promise<void>;
  } = $props();

  const start = untrack(() => drafts.get(id));
  let base = $state(start?.base ?? null);
  const fields = $state<Fields>(
    start?.fields ?? {
      title: "",
      summary: "",
      body: "",
      keywords: "",
      project: untrack(() => (section.kind === "project" ? section.name : "")),
    },
  );
  let busy = $state(false);
  let error = $state("");
  let conflict = $state.raw<Memory | null>(null);

  // Mirror edits into the shared drafts so leaving this view keeps them.
  $effect(() => {
    const copy = { ...fields };
    const blank = !copy.title && !copy.summary && !copy.body;
    if (id === "new" && blank) drafts.delete(id);
    else drafts.set(id, { base, fields: copy });
  });

  async function save(event?: Event) {
    event?.preventDefault();
    if (busy) return;
    busy = true;
    error = "";
    try {
      await saved(base ? await api.update(id, base, fields) : await api.create(fields));
    } catch (e) {
      if (e instanceof ApiError && e.current) conflict = e.current;
      else error = message(e);
    }
    busy = false;
  }

  function cancel() {
    drafts.delete(id);
    if (id === "new") router.go(section);
  }

  function keepMine() {
    base = conflict!.revision;
    conflict = null;
    save();
  }

  function takeTheirs() {
    const { title, summary, body, keywords, project, revision } = conflict!;
    Object.assign(fields, { title, summary, body, keywords: keywords ?? "", project: project ?? "" });
    base = revision;
    conflict = null;
  }

  function shortcut(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && (e.key === "s" || e.key === "Enter")) save(e);
  }
</script>

<svelte:window onkeydown={shortcut} />

<form onsubmit={save}>
  <label>
    Title
    <input bind:value={fields.title} required maxlength="120" />
  </label>
  <label>
    Summary
    <input bind:value={fields.summary} required maxlength="300" />
    <span class="muted small">One line your apps see first, to decide whether to read the rest.</span>
  </label>
  <label>
    Memory
    <textarea bind:value={fields.body} required rows="14"></textarea>
    <span class="muted small">Markdown works here.</span>
  </label>
  <label>
    Search words
    <input bind:value={fields.keywords} maxlength="300" />
    <span class="muted small">Optional. Other words your apps might look for, such as “drink, morning” for a coffee order.</span>
  </label>
  <label>
    Project
    <input bind:value={fields.project} list="projects" placeholder="None: applies everywhere" />
    <datalist id="projects">{#each projects as p (p)}<option value={p}></option>{/each}</datalist>
  </label>

  {#if conflict}
    <div class="notice" role="alert">
      <p><strong>{conflict.updated_by} changed this memory while you were editing.</strong></p>
      <pre>{conflict.body}</pre>
      <div class="row">
        <button type="button" onclick={keepMine}>Save mine over it</button>
        <button type="button" onclick={takeTheirs}>Use theirs</button>
        <span class="small">Both versions stay in History once saved.</span>
      </div>
    </div>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  <div class="row">
    <button class="primary" disabled={busy || !!conflict}>Save</button>
    <button type="button" onclick={cancel}>Cancel</button>
  </div>
</form>

<style>
  form { display: grid; gap: 18px; }
  label { display: grid; gap: 5px; font-weight: 550; }
  label > * { font-weight: 400; }
  textarea { font: 15px/1.6 var(--mono); resize: vertical; field-sizing: content; min-height: 220px; }
  pre { max-height: 220px; margin: 10px 0; overflow: auto; white-space: pre-wrap; font: 13px/1.5 var(--mono); }
</style>
