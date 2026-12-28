<script lang="ts">
  import type { Snippet } from "svelte";
  let { tone, role, children }: {
    /** `ask` is for when Portable needs the person. */
    tone: "ask" | "done" | "problem";
    role?: "alert" | "status";
    children: Snippet;
  } = $props();
</script>

<div class={["notice", tone]} {role}>{@render children()}</div>

<style>
  .notice { display: grid; gap: 10px; padding: 14px 16px; border-radius: 6px; overflow-wrap: anywhere; }
  .ask { background: var(--ask); color: var(--on-ask); }
  .ask :global(a) { color: inherit; }
  .done { background: var(--chrome); box-shadow: inset 3px 0 var(--accent); }
  .problem { background: var(--chrome); box-shadow: inset 3px 0 var(--danger); }
</style>
