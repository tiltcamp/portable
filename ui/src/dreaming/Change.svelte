<script lang="ts">
  import type { DreamItem } from "../lib/api.svelte";
  import { ALL, memories } from "../lib/router.svelte";
  import { markdown } from "../lib/format";
  import Diff from "../ui/Diff.svelte";

  let { item, undo }: { item: DreamItem; undo: (item: DreamItem) => void } = $props();

  const LABELS = { merge: "Joined", rewrite: "Reworded", remove: "Removed", keywords: "Easier to find", question: "Asked" };
  // The one that is left, for a change that leaves one.
  const kept = $derived(item.memories.find((m) => m.after)?.after);
  const edited = $derived(item.kind !== "keywords" && item.memories.some((m) => m.before));
</script>

<li id="change-{item.number}" tabindex="-1" class={["change", item.undone && "undone"]}>
  <div class="about">
    <p>
      <span class="muted">{LABELS[item.kind]}</span>
      {#each item.memories as m, i (m.id)}{i ? ", " : " "}<a href={memories(m.deleted ? { kind: "deleted" } : ALL, m.id)}>{m.title}</a>{/each}
    </p>
    {#if kept && (item.kind === "merge" || item.kind === "rewrite")}
      <!-- markdown() escapes everything in the memory itself -->
      <div class="prose result">{@html markdown(kept.body)}</div>
    {/if}
    <p class="small muted">{item.text}{#if item.answer}{" "}You said: “{item.answer}”{/if}</p>
    {#if edited}
      <details class="small">
        <summary>{item.kind === "remove" ? "What it said" : "What changed"}</summary>
        {#each item.memories as m (m.id)}
          {#if m.before}
            <p class="muted">{m.before.title}{m.after ? "" : " (removed)"}</p>
            <Diff before={m.before.body} after={m.after?.body ?? ""} />
          {/if}
        {/each}
      </details>
    {/if}
  </div>
  {#if item.undone}
    <span class="small muted">Undone</span>
  {:else if item.kind !== "question"}
    <button class="quiet" aria-label="Undo: {item.text}" onclick={() => undo(item)}>Undo</button>
  {/if}
</li>

<style>
  li.change { align-items: start; }
  li:focus { outline: none; }
  .about { display: grid; gap: 4px; }
  a { color: var(--ink); font-weight: 600; text-decoration-color: var(--control); }
  .result { font-size: 15px; line-height: 21px; display: -webkit-box; overflow: hidden; -webkit-box-orient: vertical; -webkit-line-clamp: 3; line-clamp: 3; }
  details p { margin-top: 8px; }
  .undone .about { opacity: 0.6; }
</style>
