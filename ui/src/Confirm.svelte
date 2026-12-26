<script lang="ts">
  import { message } from "./lib/api.svelte";

  let { title, detail, action, run, close }: {
    title: string;
    detail: string;
    action: string;
    run: () => Promise<unknown>;
    close: () => void;
  } = $props();

  let busy = $state(false);
  let error = $state("");

  async function confirm() {
    busy = true;
    try {
      await run();
      close();
    } catch (e) {
      error = message(e);
      busy = false;
    }
  }
  const show = (node: HTMLDialogElement) => void node.showModal();
</script>

<dialog {@attach show} onclose={close} aria-labelledby="confirm-title">
  <h2 id="confirm-title">{title}</h2>
  <p>{detail}</p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <div class="row">
    <button onclick={close}>Cancel</button>
    <button class="danger" disabled={busy} onclick={confirm}>{action}</button>
  </div>
</dialog>

<style>
  dialog { max-width: 400px; padding: 22px; border: 1px solid var(--line); border-radius: 12px; background: var(--page); color: var(--ink); }
  dialog::backdrop { background: #0006; }
  h2 { font-size: 16px; margin-bottom: 6px; }
  .row { justify-content: flex-end; margin-top: 18px; }
</style>
