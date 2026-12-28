<script lang="ts">
  import type { Memory, Revision } from "../lib/api.svelte";
  import { exact } from "../lib/format";
  import Diff from "../ui/Diff.svelte";
  import SourceMark from "../ui/SourceMark.svelte";

  let { revisions, current, viewing, view, close }: {
    revisions: Revision[];
    current: Memory;
    /** The older version on show, if any. */
    viewing: Revision | null;
    view: (revision: Revision | null) => void;
    close: () => void;
  } = $props();
</script>

<aside aria-label="History">
  <div class="row head"><h2>History</h2><button class="quiet" onclick={close}>Close</button></div>
  <ol aria-label="Versions">
    {#each revisions as r, i (r.revision)}
      <li>
        <button class="quiet" aria-current={(viewing ? viewing.revision === r.revision : i === 0) ? "true" : undefined} onclick={() => view(i ? r : null)}>
          <SourceMark name={r.written_by} />
          <span>
            <strong>{i === 0 ? "Current" : exact(r.created_at)}</strong>
            <span class="small muted">{r.deleted ? "Deleted by" : i === revisions.length - 1 ? "First saved by" : "Changed by"} {r.written_by}</span>
          </span>
        </button>
      </li>
    {/each}
  </ol>
  {#if viewing}
    <details>
      <summary>What has changed since</summary>
      {#if viewing.body === current.body}<p class="muted">Not its text, only its details.</p>
      {:else}<Diff before={viewing.body} after={current.body} />{/if}
    </details>
  {/if}
</aside>

<style>
  aside { max-width: 704px; margin: 0 auto; padding: 0 32px 48px; }
  .head { justify-content: space-between; margin-bottom: 8px; }
  ol { max-height: 50vh; margin: 0; padding: 0; overflow-y: auto; list-style: none; }
  ol button { display: flex; justify-content: flex-start; gap: 10px; width: 100%; padding: 8px; text-align: left; white-space: normal; }
  ol button > span:last-child { display: grid; min-width: 0; overflow-wrap: anywhere; }
  ol button:not(:hover, [aria-current]) { background: none; }
  ol button[aria-current] { background: var(--selected); }
  details { display: grid; margin-top: 12px; }
  details > :global(:not(summary)) { margin-top: 8px; }
  @container (min-width: 860px) {
    aside { width: 100%; margin: 0; padding: 16px; border-left: 1px solid var(--line); }
  }
  @media (max-width: 860px) { aside { padding: 0 16px 48px; } }
</style>
