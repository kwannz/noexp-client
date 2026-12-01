import test from "node:test";
import assert from "node:assert/strict";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";

test("C7 estimates complete Responses inputs at the peer, including rejected helper requests", async (t) => {
  const gateway = await createGateway();
  t.after(() => gateway.close());
  let receivedBeforeReply;
  gateway.setDefault((request) => {
    receivedBeforeReply = request.estimatedInputTokens;
    return {};
  });
  const input = [{ role: "user", content: [{ type: "input_text", text: "short" }] }];
  const body = { model: BENCH_MODEL, stream: false, instructions: "instruction", input };
  const send = (request) => fetch(gateway.baseUrl + "/responses", {
    method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(request),
  });
  async function usage(extra) {
    const reply = await send({ ...body, ...extra });
    assert.equal(reply.status, 200);
    return (await reply.json()).usage.input_tokens;
  }
  const basic = await usage({});
  const tool = { type: "function", name: "read", description: "x".repeat(100_000), parameters: { type: "object" } };
  const largeTools = await usage({ tools: [tool] });
  const call = { type: "function_call", name: "read", call_id: "c1", arguments: JSON.stringify({ value: "x".repeat(110_000) }) };
  const largeCall = await usage({ input: [...input, call] });
  assert.ok(largeTools - basic >= 25_000, `100k ASCII tool schema added ${largeTools - basic} estimated tokens`);
  assert.ok(largeCall - basic >= 27_500, `110k ASCII arguments added ${largeCall - basic} estimated tokens`);
  assert.equal(receivedBeforeReply, largeCall);
  gateway.setDefault(() => ({ status: 429, rawBody: "busy" }));
  const rejected = await send({ ...body, instructions: "x".repeat(8_000), tools: [tool] });
  assert.equal(rejected.status, 429);
  await rejected.text();
  const entry = gateway.requests.at(-1);
  assert.equal(entry.path, "/v1/responses");
  assert.ok(entry.estimatedInputTokens - largeTools >= 1_990);
});
