import { tick } from "svelte";

/** Moves the keyboard to the first of these that can be seen, once it is on the page. */
export async function focusOn(selector: string) {
  await tick();
  for (const node of document.querySelectorAll<HTMLElement>(selector)) {
    if (node.checkVisibility()) return node.focus();
  }
}
