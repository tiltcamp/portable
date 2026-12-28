<script lang="ts" module>
  // From Lobe Icons (https://lobehub.com/icons), with styles, titles and
  // backgrounds taken out. Built in, so showing one tells nobody anything.
  const files = import.meta.glob<string>("./logos/*.svg", { query: "?raw", import: "default", eager: true });
  const logo = (name: string) => files[`./logos/${name}.svg`];

  /** The first that matches is used, so the more particular go first. */
  const LOGOS: [RegExp, string][] = [
    [/claude.?code/i, "claude-code"],
    [/claude|anthropic/i, "claude"],
    [/codex/i, "codex"],
    [/openai|chatgpt/i, "openai"],
    [/cursor/i, "cursor"],
    [/gemini/i, "gemini"],
    [/antigravity/i, "antigravity"],
    [/ollama/i, "ollama"],
    [/lm.?studio/i, "lm-studio"],
    [/openrouter/i, "openrouter"],
    [/opencode/i, "opencode"],
    [/windsurf/i, "windsurf"],
    [/\bcline\b/i, "cline"],
    [/copilot/i, "copilot"],
    [/\bgoose\b/i, "goose"],
    [/\bamp\b/i, "amp"],
    [/\bjunie\b/i, "junie"],
  ];
</script>

<script lang="ts">
  import Icon, { type IconName } from "./Icon.svelte";

  /** The logo of the app something came from. Always show the name nearby. */
  let { name, large = false, fallback = "blocks" }: { name: string; large?: boolean; fallback?: IconName } = $props();

  // Gradients are looked up by id, which has to differ between copies.
  const id = $props.id();
  const svg = $derived(logo(LOGOS.find(([pattern]) => pattern.test(name))?.[1] ?? "")?.replaceAll("ID", id));
</script>

<span class={["mark", large && "large"]} aria-hidden="true">
  {#if name.toLowerCase() === "you"}<Icon name="user" />
  {:else if name === "Dreaming"}<Icon name="moon" />
  <!-- Only ever one of the files above; the name just picks which. -->
  {:else if svg}{@html svg}
  {:else}<Icon name={fallback} />{/if}
</span>

<style>
  .mark { display: inline-grid; flex: none; place-items: center; width: 22px; height: 22px; }
  .mark :global(svg) { width: 20px; height: 20px; }
  .large { width: 32px; height: 32px; }
  .large :global(svg) { width: 28px; height: 28px; }
</style>
