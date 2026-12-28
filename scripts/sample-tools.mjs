// A small MCP server with made-up answers, for the development copy and tests.
import { createInterface } from "node:readline";

const text = { type: "object", properties: { place: { type: "string" } }, required: ["place"] };
const tools = [
  { name: "forecast", title: "Forecast", description: "The weather for the next few days in a place.", inputSchema: text, annotations: { readOnlyHint: true } },
  { name: "tides", description: "When the tide is high and low at a place on the coast.", inputSchema: text, annotations: { readOnlyHint: true } },
  { name: "set_alert", title: "Set an alert", description: "Tell the user when a kind of weather is on its way.", inputSchema: text },
];
const answers = {
  initialize: ({ protocolVersion }) => ({ protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "sample", version: "1" } }),
  "tools/list": () => ({ tools }),
  "tools/call": ({ name, arguments: input }) => ({ content: [{ type: "text", text: `${name} for ${input?.place}: light rain, ${process.env.WEATHER_KEY ? "with" : "without"} a key` }] }),
  ping: () => ({}),
};
for await (const line of createInterface({ input: process.stdin })) {
  const { id, method, params } = JSON.parse(line);
  if (id === undefined) continue;
  const answer = answers[method];
  const reply = answer ? { result: answer(params ?? {}) } : { error: { code: -32601, message: "unknown method" } };
  console.log(JSON.stringify({ jsonrpc: "2.0", id, ...reply }));
}
