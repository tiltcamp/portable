import { SvelteMap } from "svelte/reactivity";
import type { Fields, Memory } from "./api.svelte";

export interface Draft {
  /** The version being edited; null for a new memory. */
  base: string | null;
  /** What it said to begin with. */
  from: Fields;
  fields: Fields;
}

export const fieldsOf = (m: Memory): Fields => ({
  title: m.title,
  summary: m.summary,
  body: m.body,
  keywords: m.keywords ?? "",
  project: m.project ?? "",
});

export const same = (a: Fields, b: Fields) => (Object.keys(a) as (keyof Fields)[]).every((k) => a[k] === b[k]);

// Edits in progress, by memory id or "new". Kept here so that looking at
// another memory mid-edit doesn't throw work away.
export const drafts = new SvelteMap<string, Draft>();

/** Whether leaving would lose something. Opening the editor alone doesn't count. */
export const unsaved = (id: string) => {
  const draft = drafts.get(id);
  return !!draft && !same(draft.from, draft.fields);
};
export const anyUnsaved = () => [...drafts.keys()].some(unsaved);

addEventListener("beforeunload", (e) => {
  if (anyUnsaved()) e.preventDefault();
});
