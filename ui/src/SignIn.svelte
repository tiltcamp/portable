<script lang="ts">
  import Copy from "./Copy.svelte";
  let { busy }: { busy: boolean } = $props();

  // The desktop app watches for this address, and answers with a new link.
  const inApp = "portableApp" in window;
  $effect(() => {
    if (inApp && !busy) location.href = "portable:sign-in";
    // Never true in a real build, where this is left out.
    if (import.meta.env.DEV && !busy) {
      const attempt = async () => {
        const response = await fetch("/dev-sign-in").catch(() => null);
        if (response?.ok) location.hash = await response.text();
      };
      attempt();
      const timer = setInterval(attempt, 1000);
      return () => clearInterval(timer);
    }
  });
</script>

<div class="wrap">
  <img src="/icon.svg" alt="" width="52" height="52" />
  <h1>Portable</h1>
  {#if busy || inApp}
    <p class="muted">Signing you in…</p>
  {:else}
    <p>To keep your memory private, this page only opens from Portable itself. Run:</p>
    <Copy text="portable open" />
    <p class="muted small">You'll need to do this again whenever Portable restarts.</p>
  {/if}
</div>

<style>
  .wrap { display: grid; gap: 14px; justify-items: center; max-width: 380px; margin: 0 auto; padding: 22vh 24px 0; text-align: center; }
  h1 { font-size: 22px; }
</style>
