import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "./server";

test("needs a fresh link to get in", async ({ page, portable, browser }) => {
  portable.add("Secret", "hidden");
  const link = portable.link();
  await page.goto(new URL("/", link).href);
  await expect(page.getByText("portable open")).toBeVisible();
  await expect(page.getByText("Secret")).toBeHidden();

  await page.goto(link);
  await expect(page.getByRole("link", { name: /Secret/ })).toBeVisible();
  expect(page.url()).not.toContain("code");
  await page.reload();
  await expect(page.getByRole("link", { name: /Secret/ })).toBeVisible();

  const other = await (await browser.newContext()).newPage();
  await other.goto(link);
  await expect(other.getByText("portable open")).toBeVisible();
});

test("write, edit, look back, restore", async ({ page, portable }) => {
  await page.goto(portable.link());
  await page.getByRole("button", { name: "Write one yourself" }).click();
  await page.getByLabel("Title").fill("Coffee");
  await page.getByLabel("What apps see first").fill("How I take it");
  await page.getByRole("textbox", { name: "Memory" }).fill("Black, **no sugar**.");
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.locator(".prose strong")).toHaveText("no sugar");

  await page.getByRole("button", { name: "Edit" }).click();
  await page.getByRole("textbox", { name: "Memory" }).fill("With oat milk.");
  await page.keyboard.press("ControlOrMeta+s");
  await expect(page.locator(".prose")).toHaveText("With oat milk.");

  await page.getByRole("button", { name: "History" }).click();
  const versions = page.getByRole("list", { name: "Versions" }).getByRole("button");
  await expect(versions).toHaveCount(2);
  await versions.nth(1).click();
  await expect(page.locator(".prose")).toContainText("no sugar");
  await page.getByRole("button", { name: "Restore this version" }).click();
  await expect(versions).toHaveCount(3);
  await expect(page.locator(".prose")).toContainText("no sugar");
});

test("says how to begin, until there is something to show", async ({ page, portable }) => {
  await page.goto(portable.link());
  await expect(page.getByRole("link", { name: "Connect an app" })).toBeVisible();
  portable.cli("app", "add", "Codex");
  await page.reload();
  await expect(page.getByText("Codex is connected.")).toBeVisible();
  await expect(page.getByRole("link", { name: "Connect an app" })).toBeHidden();
  portable.add("First", "x");
  await expect(page.getByRole("link", { name: /First/ })).toBeVisible({ timeout: 8_000 });
});

test("delete, restore, then erase forever", async ({ page, portable }) => {
  const { id } = portable.add("Old address", "12 Elm Row");
  await page.goto(portable.link());
  await page.getByRole("link", { name: /Old address/ }).click();
  const confirm = page.getByRole("dialog");
  const remove = async () => {
    await page.getByRole("button", { name: "More" }).click();
    await page.getByRole("button", { name: "Delete", exact: true }).click();
    await confirm.getByRole("button", { name: "Delete" }).click();
    await expect(page.getByText("No memories yet.")).toBeVisible();
    await page.getByRole("button", { name: "All memories" }).click();
    await page.getByRole("link", { name: "Deleted 1" }).click();
    await page.getByRole("link", { name: /Old address/ }).click();
  };
  await remove();
  await page.getByRole("button", { name: "Restore" }).click();
  await expect(page.getByRole("button", { name: "Edit" })).toBeVisible();
  await remove();
  await page.getByRole("button", { name: "Erase forever" }).click();
  await confirm.getByRole("button", { name: "Erase forever" }).click();
  await expect(page.getByText("Nothing here.")).toBeVisible();
  expect(() => portable.cli("memory", "history", id)).toThrow(/not found/);
});

test("an agent's edit is never silently overwritten", async ({ page, portable }) => {
  const m = portable.add("Plan", "first");
  await page.goto(portable.link());
  await page.getByRole("link", { name: /Plan/ }).click();
  await page.getByRole("button", { name: "Edit" }).click();
  const body = page.getByRole("textbox", { name: "Memory" });
  await body.fill("mine");
  portable.cli("memory", "update", m.id, "--base-revision", m.revision, "--body", "theirs");
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("alert")).toContainText("theirs");
  await expect(body).toHaveValue("mine");
  await page.getByRole("button", { name: "Save mine over it" }).click();
  await expect(page.locator(".prose")).toHaveText("mine");
  const bodies = portable.cli("memory", "history", m.id).revisions.map((r: any) => r.body);
  expect(bodies).toEqual(["mine", "theirs", "first"]);
});

test("what someone typed is never thrown away without asking", async ({ page, portable }) => {
  const m = portable.add("Plan", "first");
  await page.goto(portable.link());
  await page.getByRole("link", { name: /Plan/ }).click();
  await page.getByRole("button", { name: "Edit" }).click();
  const body = page.getByRole("textbox", { name: "Memory" });
  await body.fill("mine");
  await page.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
  await expect(body).toHaveValue("mine");

  portable.cli("memory", "update", m.id, "--base-revision", m.revision, "--body", "theirs");
  await page.keyboard.press("ControlOrMeta+s");
  await expect(page.getByRole("alert")).toBeInViewport();
  await page.getByRole("button", { name: "Use theirs" }).click();
  await expect(body).toHaveValue("theirs");
  await page.getByRole("button", { name: "Put my text back" }).click();
  await expect(body).toHaveValue("mine");
  await page.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Discard" }).click();
  await expect(page.locator(".prose")).toHaveText("theirs");
});

test("the keyboard is enough", async ({ page, portable }) => {
  portable.add("One", "1");
  portable.add("Two", "2");
  await page.goto(portable.link());
  await expect(page.getByRole("link", { name: /One/ })).toBeVisible();
  await page.keyboard.press("/");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(page.locator(".prose")).toHaveText("1");
  await page.getByRole("button", { name: "Edit" }).press("Enter");
  await expect(page.getByRole("textbox", { name: "Memory" })).toBeFocused();
  await page.keyboard.press("End");
  await page.keyboard.type("23");
  await page.keyboard.press("ControlOrMeta+Enter");
  await expect(page.locator(".prose")).toHaveText("123");
  await expect(page.getByRole("heading", { name: "One" })).toBeFocused();
  await page.getByRole("button", { name: "New" }).press("Enter");
  await expect(page.getByRole("textbox", { name: "Memory" })).toBeFocused();
  await expect(page).toHaveTitle("New memory · Portable");
});

test("unsaved edits survive looking at something else", async ({ page, portable }) => {
  portable.add("One", "1");
  portable.add("Two", "2");
  await page.goto(portable.link());
  await page.getByRole("link", { name: /One/ }).click();
  await page.getByRole("button", { name: "Edit" }).click();
  await page.getByRole("textbox", { name: "Memory" }).fill("half-finished");
  await page.getByRole("link", { name: /Two/ }).click();
  await expect(page.locator(".prose")).toHaveText("2");
  await page.goBack();
  await expect(page.getByRole("textbox", { name: "Memory" })).toHaveValue("half-finished");
});

test("search, projects, and live updates", async ({ page, portable }) => {
  portable.add("Deploys", "We ship with fly", "git@github.com:me/app.git");
  portable.add("Pets", "A corgi");
  await page.goto(portable.link());
  const list = page.getByRole("region", { name: "Memories" }).getByRole("listitem");
  await expect(list).toHaveCount(2);
  await page.getByLabel("Search all memories").fill("corg");
  await expect(list).toHaveCount(1);
  await expect(list).toContainText("Pets");
  await page.getByLabel("Search all memories").fill("");
  await page.getByRole("button", { name: "All memories" }).click();
  await page.getByRole("link", { name: "me/app 1" }).click();
  await expect(list).toHaveCount(1);
  await expect(list).toContainText("Deploys");
  portable.add("Tests", "Use vitest", "github.com/me/app");
  await expect(list).toHaveCount(2, { timeout: 8_000 });
});

test("a hostile memory can't run code, phone home or fake the page", async ({ page, portable }) => {
  const outside: string[] = [];
  page.on("request", (r) => {
    if (!r.url().startsWith("http://127.0.0.1")) outside.push(r.url());
  });
  portable.add("<img src=x onerror=alert(1)>", [
    "<script>window.pwned = 1</script>",
    '<img src="https://evil.example/a.png" onerror="window.pwned = 1">',
    "![track](https://evil.example/b.png)",
    "[click](javascript:window.pwned=1)",
    "[update](portable:always-update) [again](PORTABLE:update) [and](&#112;ortable:update) <portable:update>",
    "[safe](https://example.com)",
  ].join("\n\n"));
  await page.goto(portable.link());
  await page.getByRole("link", { name: /onerror/ }).click();
  const prose = page.locator(".prose");
  await expect(prose).toContainText("<script>");
  await expect(prose.locator("img, script")).toHaveCount(0);
  await expect(prose.locator("a[href^='javascript']")).toHaveCount(0);
  await expect(prose).toContainText("[again](PORTABLE:update)");
  await expect(prose.locator("a:not([href^='https://'])")).toHaveCount(0);
  await expect(prose.getByRole("link", { name: "safe" })).toHaveAttribute("rel", "noopener noreferrer");
  expect(await page.evaluate(() => (window as any).pwned)).toBeUndefined();
  expect(outside).toEqual([]);
});

test("connect and disconnect an app", async ({ page, portable, request }) => {
  await page.goto(portable.link());
  await page.getByRole("link", { name: "Apps" }).click();
  await page.getByRole("button", { name: "Connect another app" }).click();
  await page.getByText("Codex", { exact: true }).click();
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  const command = await page.getByText("export PORTABLE_TOKEN=").innerText();
  const token = command.split("=")[1]!;
  const open = () =>
    request.post(new URL("/api/v1/memory/open", page.url()).href, {
      headers: { Authorization: `Bearer ${token}` },
      data: {},
    });
  expect((await open()).status()).toBe(200);
  await page.getByRole("button", { name: "Done" }).click();
  await page.getByRole("button", { name: "Disconnect Codex" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Disconnect" }).click();
  await expect(page.getByText("No apps connected yet.")).toBeVisible();
  expect((await open()).status()).toBe(401);
});

test("an app connected by hand isn't offered again", async ({ page, portable }) => {
  for (const app of [".claude", ".codex"]) mkdirSync(join(portable.home, "user", app), { recursive: true });
  portable.cli("app", "add", "Codex");
  await page.goto(portable.link());
  await page.getByRole("link", { name: "Apps" }).click();
  await expect(page.getByRole("button", { name: "Connect Claude Code" })).toBeVisible();
  await expect(page.getByText("Codex", { exact: true })).toHaveCount(1);
  await page.getByRole("button", { name: "Disconnect Codex" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Disconnect" }).click();
  await expect(page.getByRole("button", { name: "Connect Codex", exact: true })).toBeVisible();
});

test("connect an app in one click", async ({ page, portable }) => {
  const folder = join(portable.home, "user", ".codex");
  mkdirSync(folder, { recursive: true });
  const settings = () => readFileSync(join(folder, "config.toml"), "utf8");
  await page.goto(portable.link());
  await page.getByRole("link", { name: "Apps" }).click();
  await page.getByRole("button", { name: "Connect Codex", exact: true }).click();
  await expect(page.getByText("Codex is connected.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Connect Codex", exact: true })).toBeHidden();
  expect(settings()).toContain("[mcp_servers.portable]");
  await page.getByRole("button", { name: "Disconnect Codex" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Disconnect" }).click();
  await expect(page.getByRole("button", { name: "Connect Codex", exact: true })).toBeVisible();
  expect(settings()).not.toContain("portable");
});

test("connect every app at once, from the start", async ({ page, portable }) => {
  const user = join(portable.home, "user");
  for (const app of [".claude", ".codex"]) mkdirSync(join(user, app), { recursive: true });
  // Settings that Portable can't make sense of are left as they are.
  writeFileSync(join(user, ".claude.json"), "{ oops");
  await page.goto(portable.link());
  await page.getByRole("button", { name: "Connect all" }).click();
  await expect(page.getByText("Codex is connected.")).toBeVisible();
  await expect(page.getByRole("alert")).toContainText("Claude Code couldn't be connected.");
  expect(readFileSync(join(user, ".codex/config.toml"), "utf8")).toContain("[mcp_servers.portable]");
  expect(readFileSync(join(user, ".claude.json"), "utf8")).toBe("{ oops");

  writeFileSync(join(user, ".claude.json"), "{}");
  await page.getByRole("button", { name: "Connect Claude Code" }).click();
  await expect(page.getByText("Claude Code is connected.")).toBeVisible();
  await expect(page.getByRole("alert")).toBeHidden();
  await expect(page.getByRole("button", { name: /^Connect/ })).toHaveCount(0);
});

test("Claude Desktop gets settings that work", async ({ page, portable }) => {
  await page.goto(portable.link());
  await page.getByRole("link", { name: "Apps" }).click();
  await page.getByRole("button", { name: "Connect another app" }).click();
  await page.getByText("Claude Desktop", { exact: true }).click();
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  const { command, args, env } = JSON.parse(await page.getByText('"mcpServers"').innerText())
    .mcpServers.portable;
  const request = { jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "memory_open", arguments: {} } };
  const { stdout } = spawnSync(command, args, {
    env: { ...process.env, PORTABLE_HOME: portable.home, ...env },
    input: `${JSON.stringify(request)}\n`,
    encoding: "utf8",
  });
  expect(JSON.parse(stdout).result.isError).toBe(false);
});

test("works in a narrow window", async ({ page, portable }) => {
  await page.setViewportSize({ width: 390, height: 780 });
  portable.add("Pets", `A corgi. ${"long".repeat(80)}`);
  await page.goto(portable.link());
  await page.getByRole("link", { name: /Pets/ }).click();
  await expect(page.locator(".prose")).toBeVisible();
  await expect(page.getByLabel("Search all memories")).toBeHidden();
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBe(0);
  await page.getByRole("link", { name: "Back" }).click();
  await expect(page.getByLabel("Search all memories")).toBeVisible();
  await page.getByRole("link", { name: /^Dreaming/ }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Dreaming" })).toBeInViewport();
  await page.getByRole("link", { name: "Back" }).click();
  for (const name of ["Tools", "Apps", "Settings"]) {
    await page.getByRole("link", { name }).click();
    await expect(page.getByRole("heading", { level: 1, name })).toBeInViewport();
  }
  await expect(page.getByRole("link", { name: "Memory", exact: true })).toBeInViewport();
});

test("offers updates in the desktop app, but never over unsaved edits", async ({ page, portable }) => {
  // Stands in for the app: it hears about addresses, and tells the page things.
  const asked: string[] = [];
  await page.exposeFunction("heard", (url: string) => void asked.push(url));
  await page.addInitScript(() => {
    (window as any).portableApp = true;
    (window as any).navigation.addEventListener("navigate", (e: any) => {
      if (e.destination.url.startsWith("portable:")) {
        e.preventDefault();
        (window as any).heard(e.destination.url);
      }
    });
  });
  const tell = (more: object) =>
    page.evaluate((more) => {
      (window as any).portableUpdate = { version: "9.9.9", installing: false, problem: null, canBeAutomatic: true, ...more };
      dispatchEvent(new Event("portable-update"));
    }, more);
  await page.goto(portable.link());
  const card = page.getByRole("complementary", { name: "Update" });
  await expect(page.getByText("No memories yet.")).toBeVisible();
  await expect(card).toBeHidden();
  await tell({});
  await card.getByRole("button", { name: "Install automatically" }).click();
  await card.getByRole("button", { name: "Update" }).click();
  await expect.poll(() => asked.slice(-2)).toEqual(["portable:always-update", "portable:update"]);

  await page.getByRole("button", { name: "Write one yourself" }).click();
  await page.getByRole("textbox", { name: "Title" }).fill("Half-written");
  await expect(card.getByRole("button", { name: "Update" })).toBeDisabled();
  await expect.poll(() => asked.at(-1)).toBe("portable:unsaved");

  await tell({ problem: "no space left", canBeAutomatic: false });
  await expect(card).toContainText("no space left");
  await expect(card.getByRole("button", { name: "Install automatically" })).toBeHidden();
  await card.getByRole("button", { name: "Later" }).click();
  await expect(card).toBeHidden();
  await tell({ installing: true });
  await expect(card).toContainText("Updating to 9.9.9");
});

test("pin a memory", async ({ page, portable }) => {
  portable.add("Rule", "Ask first");
  portable.add("Newer", "x");
  await page.goto(portable.link());
  await page.getByRole("link", { name: /Rule/ }).click();
  await page.getByRole("button", { name: "Pin", exact: true }).click();
  await expect(page.getByRole("button", { name: "Unpin" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Pinned" })).toBeVisible();
  await expect(page.getByRole("region", { name: "Memories" }).getByRole("listitem").first()).toContainText("Rule");
  expect(portable.cli("memory", "open").memories[0].title).toBe("Rule");
});

test("dream, answer a question, and undo", async ({ page, portable }) => {
  const { token } = portable.cli("app", "add", "App");
  portable.add("Mine", "x");
  await page.goto(portable.link());
  for (const [title, body] of [["Coffee", "Flat white"], ["Coffee order", "Oat milk"], ["Home", "Elm Row"], ["Flat", "Oak Street"]])
    await page.request.post(new URL("/api/v1/memory/create", page.url()).href, {
      headers: { Authorization: `Bearer ${token}` },
      data: { title, summary: "s", body },
    });
  // Stands in for Claude Code.
  const plan = {
    changes: [
      { action: "merge", memories: [2, 3], body: "Flat white, oat milk", because: "Both were about <b>coffee</b>." },
      { action: "rewrite", memories: [1], keywords: "letter", because: "Easier to find." },
    ],
    questions: [{ memories: [4, 5], question: "Where do you live?" }],
  };
  const folder = join(portable.home, "programs");
  mkdirSync(folder);
  writeFileSync(join(folder, "claude"), `#!/bin/sh\necho '${JSON.stringify({ structured_output: plan })}'`, { mode: 0o700 });

  // Nothing needs setting up, and it is easy to turn off.
  await page.getByRole("link", { name: /^Dreaming/ }).click();
  await expect(page.getByText("with Claude Code")).toBeVisible();
  await expect(page.getByLabel("Dream automatically")).toBeChecked();
  await page.getByLabel("Dream automatically").uncheck();
  await page.getByRole("button", { name: "Dream now" }).click();

  await expect(page.getByText("Both were about <b>coffee</b>.")).toBeVisible();
  await expect(page.getByText("Made a memory easier to find")).toBeVisible();
  await expect(page.getByRole("link", { name: /^Dreaming.*1 question/ })).toBeVisible();
  await page.getByLabel("Your answer").fill("Oak Street");
  await page.getByRole("button", { name: "Answer" }).click();
  await expect(page.getByText("will be used the next time")).toBeVisible();
  await expect(page.getByText("You said: “Oak Street”")).toBeVisible();

  await page.getByRole("button", { name: /Undo: Both/ }).click();
  await expect(page.getByText("Undone")).toBeVisible();
  expect(portable.cli("memory", "open").memories).toHaveLength(5);
  await page.reload();
  await expect(page.getByLabel("Dream automatically")).not.toBeChecked();
});

test("choose AIs, their order, and how to pick", async ({ page, portable }) => {
  const folder = join(portable.home, "programs");
  mkdirSync(folder);
  const install = (name: string, script: string) => writeFileSync(join(folder, name), `#!/bin/sh\n${script}\n`, { mode: 0o700 });
  install("claude", `if [ "$1" = auth ]; then echo '{"loggedIn":true,"subscriptionType":"max"}'; else echo '{"result":"Current week (all models): 40% used · resets Dec 29 at 4am (UTC)"}'; fi`);
  install("codex", `read a; echo '{"id":0}'; echo '{"id":1,"result":{"account":null}}'; echo '{"id":2}'; read b`);
  install("agy", "exit 1");
  await page.goto(portable.link());
  await page.getByRole("link", { name: "Settings" }).click();
  await expect(page.getByText("Uses your Max plan")).toBeVisible();
  await expect(page.getByText("60% left, resets Dec 29 at 4am")).toBeVisible();
  await expect(page.getByText("Not signed in")).toBeVisible();
  await page.getByText("Portable can't use Antigravity").click();
  await expect(page.getByText("unencrypted copy")).toBeVisible();
  // Both are used until told otherwise, and that is remembered.
  await page.getByRole("button", { name: "Stop using Codex" }).click();
  await expect(page.getByRole("button", { name: "Use Codex" })).toBeDisabled();
  await page.reload();
  await expect(page.getByRole("button", { name: "Stop using Claude Code" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Stop using Codex" })).toBeHidden();

  await page.getByRole("button", { name: "Add an online service" }).click();
  await page.getByLabel("Service", { exact: true }).selectOption("OpenAI API");
  await page.getByLabel("API key", { exact: true }).fill("sk-x");
  await page.getByLabel("Model").fill("some-model");
  await page.getByRole("button", { name: "Use OpenAI API" }).click();
  const allowed = page.getByRole("listitem").filter({ has: page.getByRole("button", { name: /Stop using/ }) });
  await expect(allowed).toHaveCount(2);
  await page.getByRole("button", { name: "Move OpenAI API up" }).click();
  await expect(allowed.first()).toContainText("OpenAI API");
  await expect(page.getByLabel("Use whichever plan has the most left")).toBeChecked();
  await page.getByLabel("Use the first one that's available").check();
  await page.reload();
  await expect(allowed.first()).toContainText("some-model");
  await expect(page.getByLabel("Use the first one that's available")).toBeChecked();
  await page.getByRole("button", { name: "Stop using OpenAI API" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Remove" }).click();
  await expect(allowed).toHaveCount(1);
});

test("add a tool server, switch things off, and remove it", async ({ page, portable }) => {
  const { token } = portable.cli("app", "add", "App");
  const sample = join(import.meta.dirname, "../../scripts/sample-tools.mjs");
  await page.goto(portable.link());
  const mcp = async (method: string, params: object = {}) => {
    const response = await page.request.post(new URL("/mcp", page.url()).href, {
      headers: { Authorization: `Bearer ${token}`, Accept: "application/json, text/event-stream", "MCP-Protocol-Version": "2025-11-25" },
      data: { jsonrpc: "2.0", id: 1, method, params },
    });
    return (await response.json()).result;
  };
  const offered = async () =>
    (await mcp("tools/list")).tools.map((t: any) => t.name).filter((n: string) => n.includes("__"));

  await page.getByRole("link", { name: "Tools" }).click();
  await page.getByRole("button", { name: "Add one that isn't listed" }).click();
  const what = page.getByLabel("Address, command or settings");
  await what.fill("https://example.com/mcp");
  await expect(page.getByLabel("API key")).toBeVisible();
  await what.fill("no-such-program --weather");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("isn't installed");
  await what.fill(`"${process.execPath}" "${sample}"`);
  await page.getByLabel("Keys").fill("WEATHER_KEY=hunter2");
  await page.getByLabel("Name").fill("Weather");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByText("Weather is ready, with 3 tools.")).toBeVisible();
  // The one it sent, kept by Portable.
  const picture = page.locator(".server img");
  await expect(picture).toHaveAttribute("src", /^data:image\/svg/, { timeout: 8_000 });
  await expect.poll(() => picture.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBeGreaterThan(0);
  expect(await offered()).toEqual(["weather__forecast", "weather__tides", "weather__set_alert"]);
  const activity = page.getByRole("region", { name: "Recent activity" });
  await expect(activity).toContainText("Nothing yet.");
  const answer = await mcp("tools/call", { name: "weather__forecast", arguments: { place: "Leith" } });
  expect(answer.content[0].text).toBe("forecast for Leith: light rain, with a key");
  await expect(activity.getByRole("listitem")).toContainText("Forecast in Weather", { timeout: 8_000 });
  await expect(activity).not.toContainText("Leith");

  await page.getByRole("button", { name: /^Weather/ }).click();
  await page.getByRole("switch", { name: "Use Set an alert" }).uncheck();
  await expect(page.getByText("2 of 3 tools on")).toBeVisible();
  expect(await offered()).toEqual(["weather__forecast", "weather__tides"]);
  await page.getByRole("switch", { name: "Use Weather" }).uncheck();
  await expect(page.getByRole("switch", { name: "Use tides" })).toBeDisabled();
  expect(await offered()).toEqual([]);
  await expect(page.locator("body")).not.toContainText("hunter2");

  await page.getByRole("button", { name: "Remove Weather" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Remove" }).click();
  await expect(page.getByRole("switch")).toHaveCount(0);
  expect(portable.cli("tool", "list").servers).toEqual([]);
});

test("pick a well-known service", async ({ page, portable }) => {
  await page.goto(portable.link());
  await page.getByRole("link", { name: "Tools" }).click();
  const services = page.getByRole("list", { name: "Services" }).getByRole("button");
  await expect(services).toHaveCount(8);
  await page.getByRole("button", { name: /^Show all/ }).click();
  expect(await services.count()).toBeGreaterThan(30);
  await page.getByLabel("Search services").fill("issues pull requests");
  await expect(services).toHaveCount(1);
  // It takes a key, so that is asked for before anything is sent anywhere.
  await services.click();
  await expect(page.getByRole("heading", { name: "Add GitHub" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Create one on its website" })).toHaveAttribute("href", /^https:\/\/github\.com\//);
  await expect(page.getByLabel("API key")).toBeFocused();
  await page.getByRole("button", { name: "Cancel" }).click();
  await page.getByLabel("Search services").fill("no such thing");
  await expect(page.getByRole("status")).toContainText("Nothing here matches.");
});

test("share a tool server that another app has", async ({ page, portable }) => {
  const folder = join(portable.home, "user");
  mkdirSync(folder);
  const sample = join(import.meta.dirname, "../../scripts/sample-tools.mjs");
  const settings = JSON.stringify({ mcpServers: {
    weather: { command: process.execPath, args: [sample] },
    old: { type: "sse", url: "https://example.com/sse" },
  } });
  writeFileSync(join(folder, ".claude.json"), settings);
  await page.goto(portable.link());
  await page.getByRole("link", { name: "Tools" }).click();
  await page.getByText("Portable can't copy old").click();
  await expect(page.getByText("doesn't support")).toBeVisible();
  await page.getByRole("button", { name: "Add weather" }).click();
  await expect(page.getByText("weather is ready, with 3 tools.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Add weather" })).toBeHidden();
  expect(readFileSync(join(folder, ".claude.json"), "utf8")).toBe(settings);
});

test("sign in to a tool server", async ({ page, context, portable }) => {
  test.slow();
  const sample = spawn(process.execPath, [join(import.meta.dirname, "../../scripts/sample-tools.mjs"), "--web", "0"]);
  try {
    const url: string = await new Promise((resolve) => sample.stdout.once("data", (d) => resolve(String(d).trim())));
    const { token } = portable.cli("app", "add", "App");
    await page.goto(portable.link());
    const forecast = async () => {
      const response = await page.request.post(new URL("/mcp", page.url()).href, {
        headers: { Authorization: `Bearer ${token}`, Accept: "application/json, text/event-stream", "MCP-Protocol-Version": "2025-11-25" },
        data: { jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "weather__forecast", arguments: { place: "Leith" } } },
      });
      return (await response.json()).result.content[0].text;
    };
    const signIn = async (link: string, choice: string) => {
      const [other] = await Promise.all([context.waitForEvent("page"), page.getByRole(link === "Sign in" ? "link" : "button", { name: link }).click()]);
      await other.getByRole("link", { name: choice }).click();
      await expect(other.getByRole("heading", { name: choice === "Allow" ? "You're signed in" : "That didn't work" })).toBeVisible();
      await other.close();
    };

    await page.getByRole("link", { name: "Tools" }).click();
    await page.getByRole("button", { name: "Add one that isn't listed" }).click();
    await page.getByLabel("Address, command or settings").fill(url);
    await page.getByLabel("Name").fill("Weather");
    await page.getByRole("button", { name: "Add", exact: true }).click();
    await expect(page.getByText("Weather needs you to sign in.")).toBeVisible();
    await signIn("Sign in", "Cancel");
    await expect(page.getByText("it was cancelled")).toBeVisible({ timeout: 8_000 });
    await page.reload();
    await signIn("Sign in to Weather", "Allow");
    await expect(page.getByText("3 tools.")).toBeVisible({ timeout: 8_000 });
    expect(await forecast()).toContain("light rain");

    // It gets a new pass by itself, until the server wants the user again.
    await page.request.get(new URL("/expire", url).href);
    expect(await forecast()).toContain("light rain");
    expect((await (await page.request.get(new URL("/expire", url).href)).json()).refreshes).toBe(1);
    await page.request.get(new URL("/forget", url).href);
    expect(await forecast()).toContain("has to sign in first");
    await expect(page.getByRole("button", { name: "Sign in to Weather" })).toBeVisible({ timeout: 8_000 });

    // Nobody can send a browser there with a sign-in we didn't start.
    await page.goto(new URL("/signed-in?code=x&state=y", page.url()).href);
    await expect(page.getByRole("heading", { name: "That didn't work" })).toBeVisible();
  } finally {
    sample.kill();
  }
});

test("sign in with an app of one's own", async ({ page, context, portable }) => {
  const sample = spawn(process.execPath, [join(import.meta.dirname, "../../scripts/sample-tools.mjs"), "--web", "0", "--own-app"]);
  try {
    const url: string = await new Promise((resolve) => sample.stdout.once("data", (d) => resolve(String(d).trim())));
    await page.goto(portable.link());
    await page.getByRole("link", { name: "Tools" }).click();
    await page.getByRole("button", { name: "Add one that isn't listed" }).click();
    await page.getByLabel("Address, command or settings").fill(url);
    await page.getByLabel("Name").fill("Weather");
    const add = page.getByRole("button", { name: "Add", exact: true });
    await add.click();
    await expect(page.getByRole("alert")).toContainText("doesn't let people sign in from Portable");
    await page.getByText("It gave me a client ID").click();
    await expect(page.getByText(`${new URL(page.url()).origin}/signed-in`)).toBeVisible();
    await page.getByLabel("Client ID").fill("mine");
    await page.getByLabel("Client secret").fill("sample-secret");
    await add.click();
    const [other] = await Promise.all([context.waitForEvent("page"), page.getByRole("link", { name: "Sign in" }).click()]);
    await other.getByRole("link", { name: "Allow" }).click();
    await expect(other.getByRole("heading", { name: "You're signed in" })).toBeVisible();
    await expect(page.getByText("3 tools.")).toBeVisible({ timeout: 8_000 });
    expect(JSON.stringify(portable.cli("tool", "list"))).not.toContain("sample-secret");
  } finally {
    sample.kill();
  }
});

test("set up Google once, for all of it", async ({ page, portable }) => {
  await page.goto(portable.link());
  await page.getByRole("link", { name: "Tools" }).click();
  await page.getByLabel("Search services").fill("google");
  const services = page.getByRole("list", { name: "Services" }).getByRole("button");
  await expect(services.filter({ hasText: "Gmail" })).toBeVisible();
  expect(await services.count()).toBeGreaterThan(6);
  await page.getByRole("button", { name: /^Google Drive/ }).click();
  await expect(page.getByRole("link", { name: "Open its setup page" })).toHaveAttribute("href", /^https:\/\/console\.cloud\.google\.com\//);
  // What its download holds fills in both.
  await page.getByLabel("Client ID").evaluate((input) => {
    const clipboardData = new DataTransfer();
    clipboardData.setData("text", JSON.stringify({ installed: { client_id: "mine", client_secret: "hunter2" } }));
    input.dispatchEvent(new ClipboardEvent("paste", { clipboardData, bubbles: true, cancelable: true }));
  });
  await expect(page.getByLabel("Client ID")).toHaveValue("mine");
  await expect(page.getByLabel("Client secret")).toHaveValue("hunter2");
});

test("shows a code for adding a computer", async ({ page, portable }) => {
  await page.goto(portable.link());
  await page.getByRole("link", { name: "Settings" }).click();
  await page.getByRole("button", { name: "Show a code" }).click();
  await expect(page.getByLabel("Code")).toHaveText(/^\w{4}-\w{4}-\w{4}$/);
  // Starting afresh doesn't lose it.
  await page.reload();
  await expect(page.getByLabel("Code")).toBeVisible();
  await page.getByRole("button", { name: "Cancel" }).click();

  await page.getByRole("button", { name: "Enter a code" }).click();
  await page.getByLabel("Code from your other computer").fill("nope");
  await page.getByRole("button", { name: "Connect" }).click();
  await expect(page.getByRole("alert")).toContainText("12 letters and digits");
  await page.getByRole("button", { name: "Cancel" }).click();

  await page.getByRole("button", { name: "Use my own server" }).click();
  await page.getByLabel("Your server's address").fill("http://example.com");
  await page.getByRole("button", { name: "Use it" }).click();
  await expect(page.getByRole("alert")).toContainText("looks like portable.example.com");
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByRole("alert")).toBeHidden();
});
