<script lang="ts">
  import { Action } from "../lib/action.svelte";
  import { api, ApiError, message, type Listing, type Memory, type Revision } from "../lib/api.svelte";
  import { drafts, fieldsOf } from "../lib/drafts.svelte";
  import { focusOn } from "../lib/focus";
  import { ago, exact, markdown, projectName } from "../lib/format";
  import { ALL, memories, router, type Scope } from "../lib/router.svelte";
  import Confirm from "../ui/Confirm.svelte";
  import Icon from "../ui/Icon.svelte";
  import Menu from "../ui/Menu.svelte";
  import SourceMark from "../ui/SourceMark.svelte";
  import Editor from "./Editor.svelte";
  import History from "./History.svelte";

  let { id, scope, listing, changed }: {
    id: string;
    scope: Scope;
    listing: Listing | null;
    changed: () => Promise<void>;
  } = $props();

  let memory = $state.raw<Memory | null>(null);
  /** Loaded when asked for, or when the memory is deleted. */
  let revisions = $state.raw<Revision[] | null>(null);
  let viewing = $state.raw<Revision | null>(null);
  let missing = $state(false);
  let loadError = $state("");
  let asking = $state<"delete" | "erase" | null>(null);
  const action = new Action();

  const deleted = $derived(revisions?.[0]?.deleted ?? false);
  const editing = $derived(id === "new" || drafts.has(id));
  // An old or deleted version when one is chosen, otherwise the current one.
  const page = $derived(viewing ?? memory ?? revisions?.[0] ?? null);
  const by = $derived(page && ("written_by" in page ? page.written_by : page.updated_by));
  const at = $derived(page && ("written_by" in page ? page.created_at : page.updated_at));

  async function load() {
    if (id === "new") return;
    try {
      memory = await api.read(id);
      if (revisions) revisions = await api.history(id);
      missing = false;
      loadError = "";
    } catch (e) {
      if (!(e instanceof ApiError && e.code === "not_found")) return void (loadError = message(e));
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

  // In a narrow window this replaces the list, taking the keyboard's place with it.
  $effect(() => {
    if (page && document.activeElement === document.body) focusOn("article h1");
  });

  function edit() {
    if (!memory) return;
    viewing = null;
    const fields = fieldsOf(memory);
    drafts.set(id, { base: memory.revision, from: fields, fields });
    focusOn("article textarea");
  }

  function toggleHistory() {
    if (revisions) return void ([revisions, viewing] = [null, null]);
    return action.run(async () => (revisions = await api.history(id)));
  }

  async function pin() {
    const worked = await action.run(async () => {
      memory = await api.pin(id, memory!.revision, !memory!.pinned);
      if (revisions) revisions = await api.history(id);
      await changed();
    });
    if (!worked) await load();
  }

  async function restore(revision: string) {
    const worked = await action.run(async () => {
      memory = await api.restore(id, revision);
      viewing = null;
      revisions = await api.history(id);
      if (scope.kind === "deleted") router.go(ALL, id);
      await changed();
    });
    if (worked) focusOn("article h1");
  }

  async function saved(m: Memory) {
    memory = m;
    drafts.delete(id);
    if (id === "new") router.go(scope.kind === "deleted" ? ALL : scope, m.id);
    else if (revisions) revisions = await api.history(m.id);
    await changed();
    focusOn("article h1");
  }

  function cancelled() {
    drafts.delete(id);
    if (id === "new") router.go(scope);
    focusOn("article h1, main h1, .list a");
  }

  async function leave() {
    router.go(scope);
    await changed();
    focusOn("main h1, .list a");
  }
</script>

<svelte:head>{#if page}<title>{page.title} · Portable</title>{/if}</svelte:head>

<div class={["reader", revisions && !deleted && !editing && "with-history"]}>
  <article>
    <a class="back" href={memories(scope)}><Icon name="back" /> Back</a>
    {#if editing}
      <Editor {id} {scope} projects={listing?.projects.map((p) => p.name) ?? []} {saved} {cancelled} />
    {:else if missing}
      <h1 tabindex="-1">This memory no longer exists</h1>
      <p class="muted">It may have been erased.</p>
    {:else if page}
      <div class="bar">
        {#if deleted}
          <button class="primary" disabled={action.busy} onclick={() => restore((viewing ?? revisions![0]!).revision)}>Restore</button>
          <button class="danger" onclick={() => (asking = "erase")}>Erase forever</button>
        {:else if viewing}
          <button class="primary" disabled={action.busy} onclick={() => restore(viewing!.revision)}>Restore this version</button>
          <button onclick={() => (viewing = null)}>Back to current</button>
        {:else}
          <button onclick={edit}>Edit</button>
          <button aria-pressed={!!memory?.pinned} disabled={action.busy} title="Your apps always see pinned memories first" onclick={pin}>
            <Icon name="pin" /> {memory?.pinned ? "Unpin" : "Pin"}
          </button>
          <button aria-expanded={!!revisions} onclick={toggleHistory}>History</button>
          <Menu label="More" end>
            {#snippet trigger()}<Icon name="more" />{/snippet}
            {#snippet children(close)}
              <button class="danger" onclick={() => (close(), (asking = "delete"))}>Delete</button>
            {/snippet}
          </Menu>
        {/if}
      </div>
      {#if action.error}<p class="error" role="alert">{action.error}</p>{/if}

      <h1 tabindex="-1">{page.title}</h1>
      <p class="by muted" title={exact(at!)}>
        <SourceMark name={by!} />
        <span>{"deleted" in page && page.deleted ? "Deleted" : "Saved"} by {by}, {viewing ? exact(at!) : ago(at!)}</span>
      </p>

      <!-- markdown() escapes everything in the memory itself -->
      <div class="prose">{@html markdown(page.body)}</div>

      <dl>
        <dt>What apps see first</dt>
        <dd>{page.summary}</dd>
        {#if page.keywords}<dt>Also found by</dt><dd>{page.keywords}</dd>{/if}
        <dt>Project</dt>
        <dd>{#if page.project}<a href={memories({ kind: "project", name: page.project })} title={page.project}>{projectName(page.project)}</a>{:else}Not tied to one{/if}</dd>
      </dl>
    {:else if loadError}
      <h1 tabindex="-1">Couldn't load this memory</h1>
      <p class="muted">{loadError}</p>
      <p><button onclick={load}>Try again</button></p>
    {/if}
  </article>

  {#if revisions && memory && !deleted && !editing}
    <History {revisions} current={memory} {viewing} view={(r) => (viewing = r)} close={toggleHistory} />
  {/if}
</div>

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
  .reader { min-height: 100%; }
  article { max-width: 704px; margin: 0 auto; padding: 16px 32px 80px; }
  .back { display: none; }
  .bar { display: flex; justify-content: flex-end; gap: 8px; min-height: 32px; margin: 0 0 24px; }
  .by { display: flex; align-items: center; gap: 8px; margin: 10px 0 28px; }
  dl { display: grid; grid-template-columns: 150px minmax(0, 1fr); gap: 10px 16px; margin: 40px 0 0; padding-top: 20px; border-top: 1px solid var(--line); overflow-wrap: anywhere; }
  dt { color: var(--muted); }
  dd { margin: 0; }
  @container (min-width: 860px) {
    .with-history { display: grid; grid-template-columns: minmax(0, 1fr) 300px; }
    .with-history article { width: 100%; }
  }
  @media (max-width: 860px) {
    article { padding: 8px 16px 48px; }
    .back { display: inline-flex; align-items: center; gap: 2px; min-height: 44px; text-decoration: none; }
    .bar { flex-wrap: wrap; justify-content: flex-start; margin-bottom: 16px; }
    dl { grid-template-columns: 1fr; gap: 2px; }
    dd { margin-bottom: 12px; }
  }
</style>
