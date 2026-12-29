// Checks that each server in the catalog answers, and still lets people in the
// way the catalog says. It only looks: it signs in to nothing.
import { readFileSync } from "node:fs";
import { join } from "node:path";

const catalog = JSON.parse(readFileSync(join(import.meta.dirname, "../crates/portable/src/tools/catalog.json"), "utf8"));
const get = (url, options = {}) => fetch(url, { ...options, signal: AbortSignal.timeout(15_000) });
const json = (url) => get(url).then((r) => (r.ok ? r.json() : null)).catch(() => null);
const first = async (urls) => {
  for (const url of urls) {
    const found = await json(url);
    if (found) return found;
  }
};
/** Where `/.well-known/` pages about an address can be. */
const about = (address, page) => {
  const { origin, pathname } = new URL(address);
  return [`${origin}/.well-known/${page}${pathname.replace(/\/$/, "")}`, `${origin}/.well-known/${page}`];
};

const hello = { jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-11-25", capabilities: {}, clientInfo: { name: "portable-catalog-check", version: "1" } } };

/** What is wrong, if anything. */
async function check({ url, access }) {
  const response = await get(url, {
    method: "POST",
    headers: { "Content-Type": "application/json", Accept: "application/json, text/event-stream" },
    body: JSON.stringify(hello),
  });
  await response.body?.cancel();
  // Google's say hello to anyone, but then do nothing until they sign in.
  const expected = { open: [200], "own-app": [200, 401] }[access] ?? [401];
  if (!expected.includes(response.status)) return `answered ${response.status}`;
  if (access === "open" || access === "key") return;
  const told = /resource_metadata="?([^",\s]+)/.exec(response.headers.get("WWW-Authenticate") ?? "")?.[1];
  const resource = await first([...(told ? [told] : []), ...about(url, "oauth-protected-resource")]);
  const issuer = resource?.authorization_servers?.[0] ?? new URL(url).origin;
  const signIn = await first([...about(issuer, "oauth-authorization-server"), ...about(issuer, "openid-configuration"), `${issuer.replace(/\/$/, "")}/.well-known/openid-configuration`]);
  if (!signIn) return "doesn't say how to sign in";
  if (access === "sign-in" && !signIn.registration_endpoint) return "no longer lets new apps sign in";
}

const problems = await Promise.all(
  catalog.map(async (server) => {
    // Once more, as any site can be down for a moment.
    for (let last = false; ; last = true) {
      const problem = await check(server).catch((e) => `didn't answer: ${e.cause?.code ?? e.message}`);
      if (!problem || last) return problem && `${server.name} (${server.url}) ${problem}`;
      await new Promise((resolve) => setTimeout(resolve, 5_000));
    }
  }),
);
const bad = problems.filter(Boolean);
console.log(bad.length ? bad.join("\n") : `All ${catalog.length} are fine.`);
process.exit(bad.length ? 1 : 0);
