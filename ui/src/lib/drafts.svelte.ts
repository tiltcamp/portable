import { SvelteMap } from "svelte/reactivity";
import type { Fields } from "./api.svelte";

export interface Draft {
  /** The version being edited; null for a new memory. */
  base: string | null;
  fields: Fields;
}

// Edits in progress, by memory id or "new". Kept here so that looking at
// another memory mid-edit doesn't throw work away.
export const drafts = new SvelteMap<string, Draft>();

addEventListener("beforeunload", (e) => {
  if (drafts.size) e.preventDefault();
});
