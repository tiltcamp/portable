<script lang="ts">
  import Copy from "../ui/Copy.svelte";
  import { fromFile, type OwnAppGuide } from "./ownApps";

  /** Takes the details of an app that someone made at a service. */
  let { guide, back, id = $bindable(), secret = $bindable() }: { guide?: OwnAppGuide; back: string; id: string; secret: string } = $props();

  function paste(event: ClipboardEvent) {
    const both = fromFile(event.clipboardData?.getData("text") ?? "");
    if (!both) return;
    event.preventDefault();
    ({ id, secret } = both);
  }
</script>

{#if guide}
  <ol>
    <li><a href={guide.page} target="_blank" rel="noopener noreferrer">Open its setup page</a>.</li>
    {#each guide.steps as step (step)}<li>{step}</li>{/each}
  </ol>
{/if}
{#if !guide || guide.back}
  <div class="field"><span>Redirect URL to give it</span><Copy text={back} /></div>
{/if}
<label class="field">
  <span>Client ID</span>
  <input bind:value={id} onpaste={paste} required={!!guide} autocomplete="off" spellcheck="false" />
</label>
<label class="field">
  <span>Client secret</span>
  <input type="password" bind:value={secret} onpaste={paste} required={!!guide} autocomplete="off" />
</label>
{#if guide?.note}<p class="small muted">{guide.note}</p>{/if}

<style>
  ol { display: grid; gap: 6px; margin: 0; padding-left: 22px; }
</style>
