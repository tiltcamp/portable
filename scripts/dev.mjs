// The development copy of Portable, which reloads as you edit. It has its own
// port and data (in .dev), so it never touches the Portable you really use.
//   node scripts/dev.mjs          run it, and open it in the browser
//   node scripts/dev.mjs --app    open it in the desktop app instead; needs the above running
//   node scripts/dev.mjs --other  run a second one, as if on another computer; needs the above running
//   node scripts/dev.mjs -- ...   run a `portable` command against it
import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, watch, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const root = join(import.meta.dirname, "..");
const home = join(root, ".dev");
const exe = process.platform === "win32" ? ".exe" : "";
const built = join(root, "target/debug", `portable${exe}`);
// Run a copy, as Windows can't rebuild a program that is running.
const program = join(home, "bin", `portable-dev${exe}`);
const port = "7679";
const page = "http://localhost:5174";
const env = {
  ...process.env,
  PORTABLE_HOME: home,
  // Only sample data is in here, and this avoids the OS keychain.
  PORTABLE_PASSPHRASE: "dev",
  // "Connect" buttons edit settings files in here, not those of your real apps.
  PORTABLE_TEST_USER: join(home, "user"),
  PORTABLE_DEV_SERVER: `http://127.0.0.1:${port}`,
  PORTABLE_DEV_PROGRAM: program,
};
delete env.PORTABLE_PASSPHRASE_FILE;
mkdirSync(join(home, "bin"), { recursive: true });
// Enough for it to think these apps are installed, and offer to connect them.
for (const app of [".claude", ".codex", "Claude"]) mkdirSync(join(env.PORTABLE_TEST_USER, app), { recursive: true });

const portable = (...args) => spawnSync(program, args, { env, encoding: "utf8" });
const running = () => portable("status").status === 0;
const cargo = (...args) => spawnSync("cargo", ["build", ...args], { cwd: root, env, stdio: "inherit" }).status === 0;

const [mode, ...rest] = process.argv.slice(2);
if (mode === "--") {
  process.exit(spawnSync(program, rest, { env, stdio: "inherit" }).status ?? 1);
} else if (mode === "--app") {
  // Otherwise the app would install a background service.
  if (!existsSync(program) || !running()) throw new Error("start `mise run dev` first");
  // Its own identity, so that it can be open beside the real app.
  env.TAURI_CONFIG = JSON.stringify({ identifier: "com.github.tiltcamp.portable.dev" });
  // Its own folder too, or it would rebuild each time the other identity had been built.
  const folder = join(root, "target/dev-app");
  if (!cargo("-p", "portable-desktop", "--target-dir", folder)) process.exit(1);
  copyFileSync(program, join(folder, "debug", `portable${exe}`));
  process.exit(spawnSync(join(folder, "debug", `portable-desktop${exe}`), { env, stdio: "inherit" }).status ?? 1);
}

if (mode === "--other") {
  if (!existsSync(program) || !running()) throw new Error("start `mise run dev` first");
  const place = join(home, "other");
  const other = { ...env, PORTABLE_HOME: place, PORTABLE_TEST_USER: join(place, "user"), PORTABLE_TEST_NAME: "Other computer" };
  mkdirSync(join(place, "bin"), { recursive: true });
  const copy = join(place, "bin", `portable-other${exe}`);
  copyFileSync(program, copy);
  const second = spawn(copy, ["serve", "--port", "7680"], { env: other, stdio: ["ignore", "ignore", "inherit"] });
  while (second.exitCode === null && spawnSync(copy, ["status"], { env: other }).status !== 0) await sleep(50);
  if (second.exitCode === null) spawnSync(copy, ["open"], { env: other, stdio: "inherit" });
  process.exit(await new Promise((resolve) => (second.exitCode === null ? second.once("exit", (code) => resolve(code ?? 0)) : resolve(1))));
}

let server;
async function restart() {
  if (server) {
    const stopped = new Promise((resolve) => server.once("exit", resolve));
    if (server.exitCode === null && server.kill()) await stopped;
  }
  copyFileSync(built, program);
  server = spawn(program, ["serve", "--port", port], { env, stdio: ["ignore", "ignore", "inherit"] });
  for (let tries = 0; tries < 100 && server.exitCode === null; tries++) {
    if (running()) return true;
    await sleep(50);
  }
  console.error("The server did not start.");
  return false;
}

if (!cargo() || !(await restart())) process.exit(1);
if (JSON.parse(portable("--json", "memory", "open").stdout).memories.length === 0) {
  portable("memory", "create", "--title", "Writing style", "--summary", "Short, plain sentences", "--body",
    "- Short, plain sentences\n- British spelling\n- No exclamation marks");
  // The rest as AI apps would leave it after a while: useful, but a bit of a mess.
  const shop = "github.com/example/shop";
  const samples = [
    ["Coffee order", "Flat white, oat milk, no sugar", "Flat white with **oat milk**. No sugar.\n\nAfter 2pm, decaf."],
    ["User's coffee", "The user drinks flat whites", "The user said they usually get a flat white, from Kaffeine on Great Titchfield Street."],
    ["Preferences", "Some things about the user", "Prefers tabs over spaces. Vegetarian. Works 10 to 6, London time."],
    ["Home airport", "Flies from Gatwick", "Prefers to fly from Gatwick. Said in March 2026."],
    ["Travel", "Airport", "The user's nearest airport is Heathrow, book from there."],
    ["Restarted the router", "Fixed the wifi on 3 June", "The wifi was down. Restarted the router and it works again now."],
    ["What JSON is", "A data format", "JSON is a text format for data, with objects, arrays, strings and numbers."],
    ["Birthday", "Sam's birthday", "Sam (partner) has a birthday on 14 September. Likes ceramics. Probably turning 40, not certain."],
    ["Deploys", "How the example project ships", "Run `make deploy` from `main`. Never on a Friday.", shop],
    ["Deployment process", "Deploying the shop", "Deploy with `make deploy`. Needs `AWS_PROFILE=shop-prod`. Takes about 6 minutes.", shop],
    ["Comments", "How the user likes code comments", "The user said, in every project: comments explain why, never what.", shop],
    ["Database", "Postgres details", "Postgres 17 on port 5433, because 5432 is taken by another project.", shop],
  ];
  // A tool server for Portable to find there.
  const weather = { command: process.execPath, args: [join(root, "scripts/sample-tools.mjs")] };
  writeFileSync(join(env.PORTABLE_TEST_USER, ".claude.json"), JSON.stringify({ mcpServers: { weather } }, null, 2));
  const tokens = ["Claude Code", "Codex", "Cursor"].map((name) => JSON.parse(portable("--json", "app", "add", name).stdout).token);
  for (const [i, [title, summary, body, project]] of samples.entries())
    await fetch(`${env.PORTABLE_DEV_SERVER}/api/v1/memory/create`, {
      method: "POST",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${tokens[i % tokens.length]}` },
      body: JSON.stringify({ title, summary, body, project }),
    });
}

const vite = spawn("npm", ["run", "dev", "--", "--port", new URL(page).port, "--strictPort", ...(process.env.PORTABLE_DEV_QUIET ? [] : ["--open"])], {
  cwd: join(root, "ui"),
  env,
  stdio: "inherit",
  shell: process.platform === "win32",
});
const stop = () => {
  server?.kill();
  vite.kill();
  process.exit();
};
process.on("SIGINT", stop);
process.on("SIGTERM", stop);
vite.on("exit", stop);

let timer;
let building = false;
let again = false;
async function rebuild() {
  if (building) return void (again = true);
  building = true;
  const began = Date.now();
  // After a compile error, the last version that worked stays up.
  if (cargo() && (await restart())) console.log(`Reloaded in ${((Date.now() - began) / 1000).toFixed(1)}s`);
  building = false;
  if (again) {
    again = false;
    rebuild();
  }
}
// `ui/dist` is for the desktop app; the browser gets UI edits from Vite directly.
for (const folder of ["crates/portable/src", "ui/dist"]) {
  watch(join(root, folder), { recursive: true }, () => {
    clearTimeout(timer);
    timer = setTimeout(rebuild, 150);
  });
}
