import { api, message, type Connected, type Found } from "../lib/api.svelte";

/** Connects apps found on this computer, one after another. */
export class Connecting {
  /** Which one it is at, if any. */
  at = $state("");
  done = $state.raw<Connected[]>([]);
  /** One that fails doesn't stop the rest. */
  failed = $state.raw<{ name: string; why: string }[]>([]);

  async run(apps: Found[], reload: () => Promise<unknown>) {
    this.clear();
    try {
      for (const app of apps) {
        this.at = app.kind;
        try {
          this.done = [...this.done, await api.connect(app.kind)];
        } catch (e) {
          this.failed = [...this.failed, { name: app.name, why: message(e) }];
        }
      }
      await reload();
    } finally {
      this.at = "";
    }
  }

  clear() {
    this.done = [];
    this.failed = [];
  }
}
