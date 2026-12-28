<script lang="ts">
  import { untrack } from "svelte";
  import { Action } from "../lib/action.svelte";
  import { api, type ToolServer } from "../lib/api.svelte";
  import Notice from "../ui/Notice.svelte";
  import Trouble from "./Trouble.svelte";

  let { server, url: ready }: { server: ToolServer; url?: string } = $props();

  let url = $state(untrack(() => ready));
  let opened = $state(false);
  const action = new Action();

  const begin = () =>
    action.run(async () => {
      url = await api.signInTools(server.id);
      // Some browsers block this, so the page offers a link as well.
      open(url, "_blank", "noopener");
      opened = true;
    });
</script>

<Notice tone="ask">
  {#if opened}
    <p role="status"><strong>Finish signing in in your browser.</strong> This page notices when you're done. <a href={url} target="_blank" rel="noopener noreferrer">Open it again</a></p>
  {:else}
    <p><strong>{server.name} needs you to sign in.</strong> Your apps then use it as you.</p>
    <div>
      {#if url}
        <a class="button primary" href={url} target="_blank" rel="noopener noreferrer" onclick={() => (opened = true)}>Sign in</a>
      {:else}
        <button class="primary" aria-label="Sign in to {server.name}" disabled={action.busy} onclick={begin}>Sign in</button>
      {/if}
    </div>
  {/if}
</Notice>
{#if action.error}<Trouble text={action.error} />{/if}
