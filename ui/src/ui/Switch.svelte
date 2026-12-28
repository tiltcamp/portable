<script lang="ts">
  /** For what takes effect right away, without a form to save. */
  let { label, on, disabled = false, change }: {
    label: string;
    on: boolean;
    disabled?: boolean;
    change: (on: boolean) => unknown;
  } = $props();
</script>

<!-- Shows what was asked for until the answer comes, whichever way it went. -->
<input type="checkbox" role="switch" aria-label={label} checked={on} {disabled}
  onchange={async (e) => { const box = e.currentTarget; await change(box.checked); box.checked = on; }} />

<style>
  /* More particular than the shared style for checkboxes. */
  input[role="switch"] {
    position: relative; width: 34px; height: 20px; border-radius: 10px; background: var(--control); appearance: none; cursor: pointer;
    transition: background 120ms;
  }
  input::before {
    content: ""; position: absolute; top: 2px; left: 2px; width: 16px; height: 16px; border-radius: 50%; background: var(--surface);
    transition: translate 120ms;
  }
  input:checked { background: var(--ink); }
  input:checked::before { translate: 14px 0; }
  input:disabled { opacity: 0.55; cursor: default; }
  @media (pointer: coarse) { input::after { content: ""; position: absolute; inset: -12px -6px; } }
  @media (forced-colors: active) { input { appearance: auto; } input::before { display: none; } }
</style>
