import MarkdownIt from "markdown-it";

// Memories are written by agents, so treat them as untrusted: raw HTML is shown
// as text, unsafe link types are dropped, and images are off because loading
// one would tell its host you read the memory.
const md = new MarkdownIt({ html: false, linkify: true }).disable("image");
// Only what a browser should open. The desktop app acts on `portable:` links.
const allowed = md.validateLink;
md.validateLink = (url) => allowed(url) && (!/^[^/?#]*:/.test(url) || /^(https?|mailto):/i.test(url));
md.renderer.rules.link_open = (tokens, i, options, _env, self) => {
  tokens[i]!.attrSet("target", "_blank");
  tokens[i]!.attrSet("rel", "noopener noreferrer");
  return self.renderToken(tokens, i, options);
};
export const markdown = (text: string) => md.render(text);

const relative = new Intl.RelativeTimeFormat(undefined, { numeric: "auto", style: "short" });
const day = new Intl.DateTimeFormat(undefined, { dateStyle: "medium" });
const exactFormat = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

export function ago(iso: string) {
  const seconds = (Date.parse(iso) - Date.now()) / 1000;
  if (seconds > -60) return "just now";
  if (seconds > -3600) return relative.format(Math.round(seconds / 60), "minute");
  if (seconds > -86400) return relative.format(Math.round(seconds / 3600), "hour");
  if (seconds > -7 * 86400) return relative.format(Math.round(seconds / 86400), "day");
  return day.format(new Date(iso));
}
export const exact = (iso: string) => exactFormat.format(new Date(iso));

/** Short enough for a list: a time today, otherwise a date. */
export function when(iso: string) {
  const at = new Date(iso);
  const today = new Date();
  if (at.toDateString() === today.toDateString()) return at.toLocaleTimeString(undefined, { timeStyle: "short" });
  const year = at.getFullYear() === today.getFullYear() ? undefined : "numeric";
  return at.toLocaleDateString(undefined, { day: "numeric", month: "short", year });
}

/** Forge projects read better without the host. */
export const projectName = (name: string) => name.replace(/^(github|gitlab)\.com\//, "");

/** "A, B, and C", as the person's language has it. */
export const list = (names: string[], type: "conjunction" | "disjunction" = "conjunction") =>
  new Intl.ListFormat(undefined, { type }).format(names);
