<script lang="ts" module>
  // AI apps are from Lobe Icons (https://lobehub.com/icons) and other services
  // from Simple Icons (https://simpleicons.org), without styles, titles or
  // backgrounds. Built in, so showing one tells nobody anything.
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
  /** Services that tools come from, called the same as their file. */
  const PLAIN = Object.keys(files)
    .map((path) => path.slice("./logos/".length, -".svg".length))
    .filter((name) => !LOGOS.some(([, file]) => file === name))
    // So that "googledrive" is tried before "google".
    .sort((a, b) => b.length - a.length);
  const OTHER_NAMES: [RegExp, string][] = [[/postgres/, "postgresql"], [/mongo/, "mongodb"], [/chrome/, "googlechrome"], [/elastic/, "elasticsearch"], [/gdrive/, "googledrive"], [/gcal/, "googlecalendar"]];

  /** Finds a logo by any name something goes by, best first. */
  function find(names: string[]) {
    for (const name of names) {
      const known = LOGOS.find(([pattern]) => pattern.test(name))?.[1];
      if (known) return logo(known);
      // "Google Drive" and "google-drive" count, but "tomake" isn't "make".
      const words = name.toLowerCase().split(/[^a-z0-9]+/).filter(Boolean);
      const joined = [...words, ...words.slice(1).map((w, i) => words[i] + w)];
      const plain = PLAIN.find((p) => joined.includes(p)) ?? OTHER_NAMES.find(([pattern]) => joined.some((w) => pattern.test(w)))?.[1];
      if (plain) return logo(plain);
    }
  }
</script>

<script lang="ts">
  import Icon, { type IconName } from "./Icon.svelte";

  /** The logo of the app something came from. Always show the name nearby. */
  let { name, also, image, large = false, fallback = "blocks" }: {
    name: string;
    /** Something else to know it by, if the name says nothing. */
    also?: string | null;
    /** Its own picture, for those without a logo here. A `data:` address. */
    image?: string | null;
    large?: boolean;
    fallback?: IconName;
  } = $props();

  // Gradients are looked up by id, which has to differ between copies.
  const id = $props.id();
  const svg = $derived(find([name, also ?? ""])?.replaceAll("ID", id));
</script>

<span class={["mark", large && "large"]} aria-hidden="true">
  {#if name.toLowerCase() === "you"}<Icon name="user" />
  {:else if name === "Dreaming"}<Icon name="moon" />
  <!-- Only ever one of the files above; the name just picks which. -->
  {:else if svg}{@html svg}
  {:else if image}<img src={image} alt="" />
  {:else}<Icon name={fallback} />{/if}
</span>

<style>
  .mark { display: inline-grid; flex: none; place-items: center; width: 22px; height: 22px; }
  .mark :global(svg) { width: 20px; height: 20px; }
  /* Most are drawn to go on white. */
  img { width: 20px; height: 20px; padding: 1px; border-radius: 5px; background: #fff; object-fit: contain; }
  .large { width: 32px; height: 32px; }
  .large :global(svg), .large img { width: 28px; height: 28px; }
</style>
