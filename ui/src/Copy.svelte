<script lang="ts">
  let { text, label = "Copy" }: { text: string; label?: string } = $props();
  let state = $state<"" | "Copied" | "Select it instead">("");

  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
      state = "Copied";
    } catch {
      state = "Select it instead";
    }
    setTimeout(() => (state = ""), 1600);
  }
</script>

<div class="copy">
  <code>{text}</code>
  <button onclick={copy} aria-live="polite">{state || label}</button>
</div>

<style>
  .copy { display: flex; align-items: start; gap: 8px; width: 100%; padding: 8px 8px 8px 12px; border: 1px solid var(--line); border-radius: 9px; background: var(--panel); text-align: left; }
  code { flex: 1; align-self: center; font: 12.5px/1.5 var(--mono); overflow-wrap: anywhere; white-space: pre-wrap; }
</style>
