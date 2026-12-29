// A small MCP server with made-up answers, for the development copy and tests.
//   node sample-tools.mjs               over standard input
//   node sample-tools.mjs --web <port>  over HTTP, for those who sign in first
//   node sample-tools.mjs --web <port> --own-app   and only with an app they made there
//   node sample-tools.mjs --web <port> --id-page   or only with an ID page, which it reads from sites/id
import { readFileSync } from "node:fs";
import { createHash, randomUUID } from "node:crypto";
import { createServer } from "node:http";
import { createInterface } from "node:readline";

const text = { type: "object", properties: { place: { type: "string" } }, required: ["place"] };
const tools = [
  { name: "forecast", title: "Forecast", description: "The weather for the next few days in a place.", inputSchema: text, annotations: { readOnlyHint: true } },
  { name: "tides", description: "When the tide is high and low at a place on the coast.", inputSchema: text, annotations: { readOnlyHint: true } },
  { name: "set_alert", title: "Set an alert", description: "Tell the user when a kind of weather is on its way.", inputSchema: text },
];
const icon = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="10" fill="#f5a623"/></svg>')}`;
const answers = {
  initialize: ({ protocolVersion }) => ({ protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "sample", version: "1", icons: [{ src: icon, mimeType: "image/svg+xml", sizes: ["any"] }] } }),
  "tools/list": () => ({ tools }),
  "tools/call": ({ name, arguments: input }) => ({ content: [{ type: "text", text: `${name} for ${input?.place}: light rain, ${process.env.WEATHER_KEY ? "with" : "without"} a key` }] }),
  ping: () => ({}),
};
/** Nothing, for messages that want no answer. */
function reply(message) {
  const { id, method, params } = JSON.parse(message);
  if (id === undefined) return;
  const answer = answers[method];
  const outcome = answer ? { result: answer(params ?? {}) } : { error: { code: -32601, message: "unknown method" } };
  return JSON.stringify({ jsonrpc: "2.0", id, ...outcome });
}

function web(port) {
  const codes = new Map();
  const own = process.argv.includes("--own-app");
  const page = process.argv.includes("--id-page") && JSON.parse(readFileSync(new URL("../sites/id/files/client.json", import.meta.url), "utf8"));
  const isPage = (id) => id === page.client_id && page.token_endpoint_auth_method === "none";
  let access, refresh, clientSecret = own ? "sample-secret" : undefined, refreshes = 0;
  const server = createServer(async (request, response) => {
    let body = "";
    for await (const part of request) body += part;
    const base = `http://127.0.0.1:${server.address().port}`;
    const { pathname, searchParams: query } = new URL(request.url, base);
    const send = (status, value, headers = {}) => {
      response.writeHead(status, { "Content-Type": "application/json", ...headers });
      response.end(typeof value === "string" ? value : JSON.stringify(value));
    };
    if (pathname === "/.well-known/oauth-protected-resource") return send(200, { resource: `${base}/mcp`, authorization_servers: [base] });
    if (pathname === "/.well-known/oauth-authorization-server")
      return send(200, { issuer: base, authorization_endpoint: `${base}/authorize`, token_endpoint: `${base}/token`, ...(page && { client_id_metadata_document_supported: true }), ...(own ? {} : { registration_endpoint: `${base}/register` }),
        response_types_supported: ["code"], code_challenge_methods_supported: ["S256"], token_endpoint_auth_methods_supported: ["client_secret_basic", "client_secret_post", "none"] });
    if (pathname === "/register" && page) return send(403, { error: "access_denied" });
    if (pathname === "/register" && !own) {
      clientSecret = randomUUID();
      return send(201, { ...JSON.parse(body), client_id: "portable", client_secret: clientSecret });
    }
    if (pathname === "/authorize") {
      if (page && !(isPage(query.get("client_id")) && page.redirect_uris.includes(query.get("redirect_uri")))) return send(400, { error: "invalid_client" });
      const code = randomUUID();
      codes.set(code, query.get("code_challenge"));
      const back = (answer) => `${query.get("redirect_uri")}?${new URLSearchParams({ ...answer, state: query.get("state") })}`.replaceAll("&", "&amp;");
      return send(200, `<title>Sample weather</title><h1>Let Portable use Sample weather?</h1><p><a href="${back({ code })}">Allow</a> <a href="${back({ error: "access_denied" })}">Cancel</a>`, { "Content-Type": "text/html" });
    }
    if (pathname === "/token") {
      const form = new URLSearchParams(body);
      const basic = Buffer.from((request.headers.authorization ?? "").replace("Basic ", ""), "base64").toString().split(":")[1];
      if ((form.get("client_secret") ?? basic) !== clientSecret) return send(401, { error: "invalid_client" });
      if (page && !isPage(form.get("client_id"))) return send(401, { error: "invalid_client" });
      const proof = createHash("sha256").update(form.get("code_verifier") ?? "").digest("base64url");
      const good = form.get("grant_type") === "refresh_token" ? form.get("refresh_token") === refresh : codes.get(form.get("code")) === proof;
      if (!good) return send(400, { error: "invalid_grant" });
      codes.delete(form.get("code"));
      if (form.get("grant_type") === "refresh_token") refreshes++;
      [access, refresh] = [randomUUID(), randomUUID()];
      return send(200, { access_token: access, refresh_token: refresh, token_type: "Bearer", expires_in: 3600 });
    }
    // For tests: what happens as time passes.
    if (pathname === "/expire") return (access = undefined), send(200, { refreshes });
    if (pathname === "/forget") return (access = refresh = undefined), send(200, {});
    if (pathname !== "/mcp") return send(404, {});
    if (!access || request.headers.authorization !== `Bearer ${access}`)
      return send(401, {}, { "WWW-Authenticate": `Bearer resource_metadata="${base}/.well-known/oauth-protected-resource"` });
    if (request.method !== "POST") return send(405, {});
    const answer = reply(body);
    return answer ? send(200, answer) : send(202, "");
  });
  server.listen(port, "127.0.0.1", () => console.log(`http://127.0.0.1:${server.address().port}/mcp`));
}

if (process.argv[2] === "--web") web(Number(process.argv[3]));
else
  for await (const line of createInterface({ input: process.stdin })) {
    const answer = reply(line);
    if (answer) console.log(answer);
  }
