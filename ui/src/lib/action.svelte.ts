import { message } from "./api.svelte";

/** Something a button does: whether it is going on, and why it failed if it did. */
export class Action {
  busy = $state(false);
  error = $state("");

  /** True if it worked. */
  async run(work: () => Promise<unknown>) {
    this.busy = true;
    this.error = "";
    try {
      await work();
      return true;
    } catch (e) {
      this.error = message(e);
      return false;
    } finally {
      this.busy = false;
    }
  }
}
