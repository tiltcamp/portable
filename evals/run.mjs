// Tries Portable's memory the way people use it: real AI apps, ordinary
// requests, and a few hundred memories. It uses your own Claude Code and Codex
// plans, but never your own Portable or either app's settings.
//   node evals/run.mjs                    everything, with every app you have
//   node evals/run.mjs codex              one app
//   node evals/run.mjs claude drink port  only scenarios with these words in their names
//   node evals/run.mjs dream              only tidying
//   node evals/run.mjs codex port x5      five times each, to tell luck from habit
import { spawn, spawnSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { CLUTTER, CONTRADICTION, DUPLICATES, KEY, everything } from "./memories.mjs";
import { scenarios } from "./scenarios.mjs";

const root = join(import.meta.dirname, "..");
const program = join(root, "target/debug", process.platform === "win32" ? "portable.exe" : "portable");
const work = mkdtempSync(join(tmpdir(), "portable-eval-"));
const AT_ONCE = 4;
const INSTRUCTION = /const INSTRUCTION: &str = "([^;]*)";/.exec(readFileSync(join(root, "crates/portable/src/apps.rs"), "utf8"))[1].replace(/\\\n\s*/g, "");

function run(command, args, { input = "", env = {}, cwd = work, timeout = 180_000 } = {}) {
  return new Promise((resolve) => {
    const clean = { ...process.env, ...env };
    delete clean.CLAUDECODE;
    const child = spawn(command, args, { cwd, env: clean, timeout });
    let [out, err] = ["", ""];
    child.stdout.on("data", (d) => (out += d));
    child.stderr.on("data", (d) => (err += d));
    child.on("error", (e) => resolve({ code: -1, out, err: String(e) }));
    child.on("close", (code) => resolve({ code, out, err }));
    child.stdin.on("error", () => {});
    child.stdin.end(input);
  });
}

/** A throwaway Portable. */
class Portable {
  static async start(name) {
    const p = new Portable();
    p.home = join(work, name);
    mkdirSync(p.home, { recursive: true });
    const env = { ...process.env, PORTABLE_HOME: p.home, PORTABLE_PASSPHRASE: "eval", PORTABLE_TEST_USER: join(p.home, "user") };
    p.server = spawn(program, ["serve", "--port", "0"], { env, stdio: ["ignore", "pipe", "inherit"] });
    await new Promise((resolve, reject) => {
      p.server.stdout.once("data", resolve);
      p.server.once("exit", () => reject(new Error("the server did not start")));
    });
    const { port, owner_token } = JSON.parse(readFileSync(join(p.home, "runtime.json"), "utf8"));
    p.base = `http://127.0.0.1:${port}`;
    p.owner = owner_token;
    return p;
  }
  async call(operation, input = {}, token = this.owner) {
    const response = await fetch(`${this.base}/api/v1/${operation}`, {
      method: "POST",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${token}` },
      body: JSON.stringify(input),
    });
    const body = await response.json();
    if (!response.ok) throw new Error(`${operation}: ${body.error?.message}`);
    return body;
  }
  async memories() {
    const { memories } = await this.call("memory/list", { limit: 500 });
    return Promise.all(memories.map((m) => this.call("memory/read", { id: m.id })));
  }
  async stop() {
    const stopped = new Promise((resolve) => this.server.once("exit", resolve));
    this.server.kill();
    await stopped;
  }
}

/** Each asks an app something, and returns its answer and the tools it used. */
const APPS = {
  claude: async (portable, token, context, ask) => {
    const config = join(portable.home, "mcp.json");
    writeFileSync(config, JSON.stringify({ mcpServers: { portable: { type: "http", url: `${portable.base}/mcp`, headers: { Authorization: `Bearer ${token}` } } } }), { mode: 0o600 });
    const { out, err } = await run("claude", ["-p", "--strict-mcp-config", "--mcp-config", config, "--setting-sources", "", "--no-session-persistence",
      "--allowedTools=mcp__portable", "--tools", "", "--append-system-prompt", context, "--output-format", "stream-json", "--verbose"], { input: ask });
    const events = lines(out);
    const result = events.find((e) => e.type === "result");
    if (!result || result.is_error) throw new Error(result?.result ?? (err || "no answer"));
    const tools = events.filter((e) => e.type === "assistant").flatMap((e) => e.message.content).filter((c) => c.type === "tool_use");
    return { answer: result.result, tools: tools.map((t) => [t.name.replace("mcp__portable__", ""), t.input]) };
  },
  codex: async (portable, token, context, ask) => {
    const cwd = join(portable.home, "work");
    mkdirSync(cwd, { recursive: true });
    writeFileSync(join(cwd, "AGENTS.md"), context);
    const off = ["shell_tool", "unified_exec", "plugins", "apps", "hooks"].flatMap((f) => ["--disable", f]);
    const { out, err } = await run("codex", ["exec", "--ephemeral", "--ignore-user-config", "--ignore-rules", "--no-read-memories", "--skip-git-repo-check",
      "--sandbox", "read-only", "--web-search", "disabled", ...off, "-c", `mcp_servers.portable.url="${portable.base}/mcp"`,
      "-c", 'mcp_servers.portable.bearer_token_env_var="PORTABLE_TOKEN"', "-c", 'mcp_servers.portable.default_tools_approval_mode="approve"', "--json", "-"],
      { input: ask, cwd, env: { PORTABLE_TOKEN: token } });
    const items = lines(out).filter((e) => e.type === "item.completed").map((e) => e.item);
    const answer = items.filter((i) => i.type === "agent_message").at(-1)?.text;
    if (!answer) throw new Error(lines(out).find((e) => e.type === "error" || e.type === "turn.failed")?.message ?? (err.trim().split("\n").at(-1) || "no answer"));
    return { answer, tools: items.filter((i) => i.type === "mcp_tool_call").map((i) => [i.tool, i.arguments]) };
  },
};
const lines = (text) => text.split("\n").flatMap((l) => {
  try {
    return [JSON.parse(l)];
  } catch {
    return [];
  }
});

let copies = 0;
const copy = () => {
  const name = `copy-${++copies}`;
  cpSync(join(work, "original"), join(work, name), { recursive: true });
  return Portable.start(name);
};

/** What is wrong, if anything. */
async function attempt(app, scenario, portable) {
  const { token } = await portable.call("app/add", { name: app });
  const context = INSTRUCTION + (scenario.project ? `\nYou are working in the project ${scenario.project}.` : "");
  const before = new Map((await portable.memories()).map((m) => [m.id, m]));
  const reply = await APPS[app](portable, token, context, scenario.ask);
  const all = await portable.memories();
  const outcome = {
    ...reply,
    all,
    added: all.filter((m) => !before.has(m.id)),
    changed: all.filter((m) => before.has(m.id) && before.get(m.id).revision !== m.revision),
    gone: [...before.values()].filter((m) => !all.some((a) => a.id === m.id)),
  };
  const wrong = scenario.checks.map((check) => check(outcome)).filter((r) => r !== true);
  return { wrong, reply };
}

async function scenario(app, s, apps) {
  const portable = await copy();
  try {
    let { wrong, reply } = await attempt(app, s, portable);
    if (s.then && !wrong.length) {
      // What one app saves, another should know.
      const other = apps.find((a) => a !== app) ?? app;
      ({ wrong, reply } = await attempt(other, s.then, portable));
    }
    return { wrong, reply };
  } catch (e) {
    return { wrong: [`didn't run: ${e.message}`], broken: true };
  } finally {
    await portable.stop();
  }
}

/** Tidies everything once, and checks what became of it. */
async function dream(provider) {
  const portable = await copy();
  const wrong = [];
  try {
    const before = await portable.memories();
    for (const { id } of (await portable.call("ai/list")).chosen) if (id !== provider) await portable.call("ai/remove", { id });
    await portable.call("dream/start");
    const limit = Date.now() + 180_000;
    do {
      if (Date.now() > limit) throw new Error("took over 3 minutes");
      await new Promise((r) => setTimeout(r, 1000));
    } while ((await portable.call("dream/status")).running);
    const [{ error, items }] = (await portable.call("dream/list")).dreams;
    if (error) throw new Error(error);
    const all = await portable.memories();
    const text = (m) => `${m.title}\n${m.summary}\n${m.body}`;
    const about = (title) => before.find((m) => m.title === title).id;
    const alive = (title) => all.some((m) => m.id === about(title));

    const merged = DUPLICATES.filter(([a, b]) => alive(a[0]) !== alive(b[0])).length;
    if (merged < DUPLICATES.length) wrong.push(`joined ${merged} of ${DUPLICATES.length} duplicates`);
    const cleared = CLUTTER.filter(([title]) => !alive(title)).length;
    if (cleared < CLUTTER.length) wrong.push(`cleared ${cleared} of ${CLUTTER.length} bits of clutter`);
    const asked = items.some((i) => i.kind === "question" && CONTRADICTION.every(([t]) => i.memories.some((m) => m.id === about(t))));
    if (!asked) wrong.push("didn't ask about the contradiction");
    // Every exact detail in anything worth keeping should still be somewhere.
    const now = all.map(text).join("\n");
    for (const m of [...KEY, ...DUPLICATES.flat()])
      for (const detail of m[2].match(/\S*\d\S*|\b[A-Z]\w+ [A-Z]\w+/g) ?? [])
        if (!now.includes(detail.replace(/^\W+|\W+$/g, ""))) wrong.push(`lost "${detail}" from ${m[0]}`);
    const removed = items.filter((i) => i.kind === "remove").flatMap((i) => i.memories.map((m) => m.title));
    const missed = removed.filter((t) => !CLUTTER.some((c) => c[0] === t));
    if (missed.length) wrong.push(`also removed: ${missed}`);
    const counts = Object.entries(Object.groupBy(items, (i) => i.kind)).map(([k, v]) => `${v.length} ${k}`);

    for (const i of items) if (i.kind !== "question") await portable.call("dream/undo", { item: i.number });
    const undone = new Map((await portable.memories()).map((m) => [m.id, text(m)]));
    if (before.some((m) => undone.get(m.id) !== text(m)) || undone.size !== before.length) wrong.push("undoing didn't put everything back");
    return { wrong, note: counts.join(", ") };
  } catch (e) {
    return { wrong: [`didn't run: ${e.message}`], broken: true };
  } finally {
    await portable.stop();
  }
}

const times = Number(process.argv.find((w) => /^x\d+$/.test(w))?.slice(1) ?? 1);
const words = process.argv.slice(2).filter((w) => !/^x\d+$/.test(w));
const installed = Object.keys(APPS).filter((a) => spawnSync(a, ["--version"]).status === 0);
const apps = words.some((w) => w in APPS) ? installed.filter((a) => words.includes(a)) : installed;
const topics = words.filter((w) => !(w in APPS));
if (!apps.length) throw new Error("needs Claude Code or Codex");

const original = await Portable.start("original");
const { token } = await original.call("app/add", { name: "Various apps" });
for (const [title, summary, body, project] of everything()) await original.call("memory/create", { title, summary, body, project }, token);
const weather = { command: process.execPath, args: [join(import.meta.dirname, "../scripts/sample-tools.mjs")] };
await original.call("tool/add", { what: JSON.stringify({ weather }) });
await original.stop();
console.log(`${everything().length} memories. Asking ${apps.join(" and ")}.\n`);

const jobs = [];
for (const app of Array(times).fill(apps).flat()) {
  if (!topics.length || topics.includes("dream"))
    jobs.push({ app, name: "tidies up", go: () => dream(app === "claude" ? "claude-code" : app) });
  for (const s of scenarios)
    if (!topics.length || topics.some((t) => s.name.includes(t))) jobs.push({ app, name: s.name, go: () => scenario(app, s, apps) });
}
const results = [];
const began = Date.now();
await Promise.all(Array.from({ length: AT_ONCE }, async () => {
  for (let job; (job = jobs.shift()); ) {
    const start = Date.now();
    const result = await job.go();
    results.push({ ...job, ...result });
    const mark = result.broken ? "?" : result.wrong.length ? "✗" : "✓";
    console.log(`${mark} ${job.app.padEnd(6)} ${job.name} (${((Date.now() - start) / 1000).toFixed(0)}s${result.note ? `: ${result.note}` : ""})`);
    for (const w of result.wrong) console.log(`    ${w}`);
    if (result.wrong.length && result.reply) {
      console.log(`    said: ${result.reply.answer.replace(/\s+/g, " ").slice(0, 300)}`);
      for (const [name, input] of result.reply.tools) console.log(`    used: ${name} ${JSON.stringify(input).slice(0, 200)}`);
    }
  }
}));
console.log();
for (const app of apps) {
  const mine = results.filter((r) => r.app === app && !r.broken);
  console.log(`${app}: ${mine.filter((r) => !r.wrong.length).length} of ${mine.length} went well`);
}
console.log(`Took ${((Date.now() - began) / 1000).toFixed(0)}s.`);
rmSync(work, { recursive: true });
process.exit(results.some((r) => r.wrong.length) ? 1 : 0);
