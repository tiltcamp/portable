<script lang="ts">
  import { api, ApiError, message, type Listing, type Memory, type Revision } from "./lib/api.svelte";
  import { drafts } from "./lib/drafts.svelte";
  import { ago, exact, markdown, projectName } from "./lib/format";
  import { router, type Section } from "./lib/router.svelte";
  import Confirm from "./Confirm.svelte";
  import Editor from "./Editor.svelte";

  let { id, section, listing, changed }: {
    id: string;
    section: Section;
    listing: Listing | null;
    changed: () => Promise<void>;
  } = $props();

  let memory = $state.raw<Memory | null>(null);
  let revisions = $state.raw<Revision[] | null>(null);
  let viewing = $state.raw<Revision | null>(null);
  let missing = $state(false);
  let error = $state("");
  let asking = $state<"delete" | "erase" | null>(null);

  const deleted = $derived(revisions?.[0]?.deleted ?? false);
  const draft = $derived(drafts.get(id));
  // An old or deleted version when one is chosen, otherwise the current one.
  const page = $derived(viewing ?? memory ?? revisions?.[0] ?? null);

  async function load() {
    if (id === "new") return;
    try {
      memory = await api.read(id);
      if (revisions) revisions = await api.history(id);
      missing = false;
      error = "";
    } catch (e) {
      if (!(e instanceof ApiError && e.code === "not_found")) return void (error = message(e));
      // Deleted memories can only be reached through their history.
      memory = null;
      try {
        revisions = await api.history(id);
        missing = false;
      } catch {
        missing = true;
      }
    }
  }

  // Follow changes made elsewhere while this memory is open.
  $effect(() => {
    void listing;
    load();
  });

  function edit() {
    if (!memory) return;
    viewing = null;
    const { title, summary, body, keywords, project, revision } = memory;
    drafts.set(id, { base: revision, fields: { title, summary, body, keywords: keywords ?? "", project: project ?? "" } });
  }

  async function toggleHistory() {
    if (revisions) return void ([revisions, viewing] = [null, null]);
    try {
      revisions = await api.history(id);
    } catch (e) {
      error = message(e);
    }
  }

  async function pin() {
    try {
      memory = await api.pin(id, memory!.revision, !memory!.pinned);
      if (revisions) revisions = await api.history(id);
      await changed();
    } catch (e) {
      error = message(e);
      await load();
    }
  }

  async function restore(revision: string) {
    try {
      memory = await api.restore(id, revision);
      viewing = null;
      revisions = await api.history(id);
      if (section.kind === "deleted") router.go({ kind: "all" }, id);
      await changed();
    } catch (e) {
      error = message(e);
    }
  }

  async function saved(m: Memory) {
    memory = m;
    drafts.delete(id);
    if (revisions) revisions = await api.history(m.id);
    if (id === "new") router.go(section.kind === "deleted" ? { kind: "all" } : section, m.id);
    await changed();
  }

  async function leave() {
    router.go(section);
    await changed();
  }
</script>

<article>
  {#if draft || id === "new"}
    <Editor {id} {section} projects={listing?.projects.map((p) => p.name) ?? []} {saved} />
  {:else if missing}
    <p class="empty">This memory no longer exists.</p>
  {:else if page}
    <header>
      <h1>{page.title}</h1>
      <p class="summary">{page.summary}</p>
      <div class="row small muted">
        {#if page.pinned}<span class="tag">Pinned</span>{/if}
        {#if page.project}<span class="tag" title={page.project}>{projectName(page.project)}</span>{/if}
        {#if "written_by" in page}
          <span>{page.deleted ? "Deleted" : "Written"} by {page.written_by}, {exact(page.created_at)}</span>
        {:else}
          <span title={exact(page.updated_at)}>Saved by {page.updated_by}, {ago(page.updated_at)}</span>
        {/if}
      </div>
      <div class="row actions">
        {#if deleted}
          <button class="primary" onclick={() => restore((viewing ?? revisions![0]!).revision)}>Restore</button>
          <button class="danger" onclick={() => (asking = "erase")}>Erase forever</button>
        {:else if viewing}
          <button class="primary" onclick={() => restore(viewing!.revision)}>Restore this version</button>
          <button onclick={() => (viewing = null)}>Back to current</button>
        {:else}
          <button onclick={edit}>Edit</button>
          <button aria-pressed={!!memory?.pinned} title="Your apps always see pinned memories first" onclick={pin}>
            {memory?.pinned ? "Unpin" : "Pin"}
          </button>
          <button aria-expanded={!!revisions} onclick={toggleHistory}>History</button>
          <button class="danger quiet" onclick={() => (asking = "delete")}>Delete</button>
        {/if}
      </div>
    </header>

    {#if revisions && !deleted}
      <ol aria-label="Versions">
        {#each revisions as r, i (r.revision)}
          <li>
            <button
              class="quiet"
              aria-current={(viewing ? viewing.revision === r.revision : i === 0) ? "true" : undefined}
              onclick={() => (viewing = i === 0 ? null : r)}
            >
              {i === 0 ? "Current" : exact(r.created_at)}
              <span class="muted">{r.deleted ? "deleted by" : "by"} {r.written_by}</span>
            </button>
          </li>
        {/each}
      </ol>
    {/if}

    <!-- markdown() escapes everything in the memory itself -->
    <div class="prose">{@html markdown(page.body)}</div>
    {#if page.keywords}<p class="keywords small muted">Search words: {page.keywords}</p>{/if}
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
</article>

{#if asking === "delete" && memory}
  <Confirm
    title="Delete this memory?"
    detail="Your apps will no longer see it. You can restore it from Deleted."
    action="Delete"
    run={async () => {
      await api.remove(id, memory!.revision);
      await leave();
    }}
    close={() => (asking = null)}
  />
{:else if asking === "erase"}
  <Confirm
    title="Erase this memory forever?"
    detail="This destroys the memory and every earlier version of it. It can't be undone."
    action="Erase forever"
    run={async () => {
      await api.erase(id);
      await leave();
    }}
    close={() => (asking = null)}
  />
{/if}

<style>
  article { max-width: 740px; margin: 0 auto; padding: 40px 40px 80px; }
  header { padding-bottom: 20px; margin-bottom: 24px; border-bottom: 1px solid var(--line); }
  h1 { font: 600 28px/1.25 var(--prose); overflow-wrap: anywhere; }
  .summary { margin: 6px 0 12px; font-size: 15px; color: var(--muted); overflow-wrap: anywhere; }
  .keywords { margin-top: 28px; overflow-wrap: anywhere; }
  .actions { margin-top: 16px; }
  ol { max-height: 220px; margin: 0 0 24px; padding: 6px; overflow-y: auto; list-style: none; border: 1px solid var(--line); border-radius: 9px; background: var(--panel); }
  ol button { width: 100%; text-align: left; }
  ol button[aria-current] { background: var(--tint); }
  @media (max-width: 860px) { article { padding: 20px 20px 60px; } }
</style>
