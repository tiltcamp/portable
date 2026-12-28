// Gives each test its own real Portable server with an empty memory.
import { test as base } from "@playwright/test";
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const binary = join(import.meta.dirname, "../../target/debug/portable");

export interface Portable {
  home: string;
  cli(...args: string[]): any;
  link(): string;
  /** Saves a memory as someone other than the browser user would see it. */
  add(title: string, body: string, project?: string): any;
}

export const test = base.extend<{ portable: Portable }>({
  portable: async ({}, use) => {
    const home = mkdtempSync(join(tmpdir(), "portable-ui-"));
    const env = { ...process.env, PORTABLE_HOME: home, PORTABLE_PASSPHRASE: "test", PORTABLE_TEST_USER: join(home, "user"), PORTABLE_TEST_PROGRAMS: join(home, "programs") };
    const server = spawn(binary, ["serve", "--port", "0"], { env, stdio: ["ignore", "pipe", "inherit"] });
    await new Promise((resolve, reject) => {
      server.stdout.once("data", resolve);
      server.once("exit", () => reject(new Error("the server did not start")));
    });
    const run = (args: string[]) => execFileSync(binary, args, { env, encoding: "utf8" });
    const cli = (...args: string[]) => JSON.parse(run(["--json", ...args]));
    await use({
      home,
      cli,
      link: () => run(["open", "--print"]).trim(),
      add: (title, body, project) =>
        cli("memory", "create", "--title", title, "--summary", `About ${title}`, "--body", body,
          ...(project ? ["--project", project] : [])),
    });
    server.kill();
    await new Promise((resolve) => server.once("exit", resolve));
    rmSync(home, { recursive: true });
  },
});
export { expect } from "@playwright/test";
