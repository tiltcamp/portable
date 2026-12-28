import type { Dream, DreamItem } from "../lib/api.svelte";

const count = (n: number, one: string, many: string) => (n === 1 ? one : many.replace("#", String(n)));

/** What a dream did, in a sentence. */
export function outcome(dream: Dream) {
  if (dream.error) return "It didn't finish.";
  const done = (kind: DreamItem["kind"]) => dream.items.filter((i) => i.kind === kind && !i.undone);
  const joined = done("merge").reduce((n, i) => n + i.memories.length, 0);
  const parts = [
    joined && `joined ${joined} memories into ${done("merge").length}`,
    done("rewrite").length && count(done("rewrite").length, "reworded 1", "reworded #"),
    done("remove").length && count(done("remove").length, "removed 1", "removed #"),
    done("keywords").length && count(done("keywords").length, "made 1 easier to find", "made # easier to find"),
  ].filter((p) => typeof p === "string");
  if (!parts.length) return "Nothing needed tidying.";
  const text = new Intl.ListFormat("en").format(parts);
  return `${text[0]!.toUpperCase()}${text.slice(1)}.`;
}
