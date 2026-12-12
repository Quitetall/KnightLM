// A provider registered in Settings answers the Assistant: the composer offers
// it with its models, the turn goes to that provider's endpoint with the model
// picked, and the stored turn names the provider that answered. The scripted
// provider listens on a free port, so the app's MODEL_URL does not matter here.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { withProvider } = require("./mock_provider");

const asked = [];
function reply(say, request) {
  if (request.url.endsWith("/models")) {
    return say.json(200, { object: "list", data: [{ id: "fixture-registered" }] });
  }
  asked.push({ url: request.url, model: request.payload.model, user: request.user });
  say.words("answered by the registered provider", 30, [5, 5]);
}

withProvider(0, reply, port => withBrowser(async ({ evaluate, setField, press, view, open }) => {
  const api = (method, path, body) => evaluate(`fetch(${JSON.stringify(path)}, {method: ${JSON.stringify(method)},
    headers: {"content-type": "application/json"}, body: ${body ? JSON.stringify(JSON.stringify(body)) : "undefined"}})
    .then(async r => ({status: r.status, body: await r.json().catch(() => null)}))`);

  await view("home");
  const added = await api("POST", "/api/providers", { label: "Fixture provider " + Date.now(), base_url: `http://127.0.0.1:${port}/v1` });
  assert.equal(added.status, 200, "the provider was not registered: " + JSON.stringify(added));
  const id = added.body.id;
  const reference = "provider:" + id;
  try {
    const models = await api("POST", `/api/providers/${id}/models`);
    assert.equal(models.status, 200, "the provider's models were not read: " + JSON.stringify(models));

    await open("workbench", "assistant");
    await press("button", "New chat");
    await waitFor(() => evaluate('!!document.querySelector(".chat-input textarea") && !!localStorage.getItem("rbc.ai.session")'), "New chat did not open");

    // The composer offers the provider, and picking it chooses its model.
    await waitFor(() => evaluate(`[...document.querySelectorAll(".model-provider option")].some(o => o.value === ${JSON.stringify(reference)})`),
      "the composer does not offer the registered provider");
    await evaluate(`(() => {
      const select = document.querySelector(".model-provider");
      select.value = ${JSON.stringify(reference)};
      select.dispatchEvent(new Event("change", {bubbles: true}));
    })()`);
    await waitFor(() => evaluate('document.querySelector(".model-override").value === "fixture-registered" && !document.querySelector(".provider-missing")'),
      "picking the provider did not choose its model");
    assert.ok(await evaluate('[...document.querySelectorAll("#assistant-models option")].some(o => o.value === "fixture-registered")'),
      "the model field does not offer the provider's models");

    await setField(".chat-input textarea", "hello registered");
    await press(".chat-input button", "Send");
    await waitFor(() => evaluate('[...document.querySelectorAll(".chat-msg.assistant")].some(m => m.textContent.includes("answered by the registered provider"))'),
      "the registered provider's answer did not show");
    const call = asked.find(entry => entry.user.startsWith("hello registered"));
    assert.ok(call && call.model === "fixture-registered" && call.url.endsWith("/chat/completions"),
      "the turn did not reach the registered provider: " + JSON.stringify(asked));
    const session = await evaluate('localStorage.getItem("rbc.ai.session")');
    const turns = await api("GET", `/api/ai/sessions/${session}/turns`);
    const answer = turns.body.find(turn => turn.role === "assistant");
    assert.equal(JSON.parse(answer.model_json).provider, reference, "the turn does not record its provider: " + answer.model_json);

    // KnightLM (LAMU) is a route of its own: picking it leaves the provider.
    await evaluate('document.querySelector(".composer-knightlm").click()');
    await waitFor(() => evaluate('document.querySelector(".model-provider").value === ""'), "KnightLM did not leave the registered provider");
  } finally {
    await api("DELETE", `/api/providers/${id}`);
  }
  console.log("AI_PROVIDER_PASS");
}, { width: 1500, height: 1000 })).catch(error => {
  console.error(error);
  console.log("AI_PROVIDER_FAIL");
  process.exitCode = 1;
});
