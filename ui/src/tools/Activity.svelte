<script lang="ts">
  import { Action } from "../lib/action.svelte";
  import { api, type ToolUse } from "../lib/api.svelte";
  import { ago, exact } from "../lib/format";
  import SourceMark from "../ui/SourceMark.svelte";

  /** What apps have used tools for lately. */
  let uses = $state.raw<ToolUse[] | null>(null);
  let more = $state(false);
  let limit = $state(5);
  const loading = new Action();

  const load = () => loading.run(async () => void ({ uses, more } = await api.toolActivity(limit)));
  $effect(() => {
    load();
    const timer = setInterval(load, 5000);
    return () => clearInterval(timer);
  });
</script>

{#if uses}
  <section aria-labelledby="activity">
    <h2 id="activity">Recent activity</h2>
    <p class="muted">Which app used which tool in the last 30 days. Apart from error messages, what was sent or came back isn't kept.</p>
    {#if !uses.length}<p>Nothing yet. The next time a connected app uses one of these tools, it shows here.</p>{:else}
    <ul class="rows">
      {#each uses as u (u.id)}
        <li>
          <SourceMark name={u.app} large />
          <div class="about">
            <p><strong>{u.tool}</strong> in {u.server}</p>
            <p class="small muted">{u.app}, <time datetime={u.created_at} title={exact(u.created_at)}>{ago(u.created_at)}</time>{u.finished_at ? "" : ". Still going"}</p>
            {#if u.error}<p class="small error">Didn't work: {u.error}</p>{/if}
          </div>
        </li>
      {/each}
    </ul>
    {/if}
    {#if more}<div><button onclick={() => (limit = limit < 25 ? 25 : limit + 50)}>Show more</button></div>{/if}
  </section>
{/if}
