// Granting board-write to a conversation lets the model write without asking,
// and revoking it brings the approval queue back. The model is scripted here,
// on RBC_CDP_PROVIDER_PORT (8100 by default); the app's MODEL_URL must point at it.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { withProvider, plainTurn } = require("./mock_provider");

// The board the model writes to once the test has chosen one; before that, the
// first board list_boards names.
let target;

function reply(say, request) {
  if (!/play/i.test(request.user)) return plainTurn(say, request);
  const result = request.messages.filter(message => message.role === "tool").pop();
  if (!result) {
    say.toolCall("list_boards", {});
    return say.end("tool_calls", [5, 2]);
  }
  const listed = /"board_id"\s*:\s*"([^"]+)"/.exec(String(result.content || ""));
  if (!listed) return say.end("stop", [9, 4]);
  say.toolCall("play_move", { board_id: target || listed[1], move: "e4", expected_revision: 1 }, "call_2");
  say.end("tool_calls", [7, 3]);
}

withProvider(Number(process.env.RBC_CDP_PROVIDER_PORT || 8100), reply, () => withBrowser(async ({ evaluate, press, setField, view, open }) => {
  const send = async text => {
    await setField(".chat-input textarea", text);
    await press(".chat-input button", "Send");
  };
  const row = id => evaluate(`fetch("/api/boards/" + ${JSON.stringify(id)}).then(r => r.json())`);
  const sessions = () => evaluate('fetch("/api/ai/sessions").then(r => r.json())');
  const boardWrite = `[...document.querySelectorAll(".auto-approve label")].find(label => label.textContent.trim() === "board-write")?.querySelector('input[type="checkbox"]')`;

  await view("home");
  await open("workbench", "assistant");
  await press("button", "New chat");
  await waitFor(() => evaluate('!!document.querySelector(".chat-input textarea") && !!localStorage.getItem("rbc.ai.session")'), "New chat did not open");
  const board = await evaluate(`(async () => {
    const post = (path, body) => fetch(path, {method: "POST", headers: {"content-type": "application/json"}, body: JSON.stringify(body)}).then(r => r.json());
    const workspace = await post("/api/workspaces", {title: "Scopes", kind: "analysis"});
    const board = await post("/api/boards", {parent_kind: "workspace", parent_id: workspace.id, title: "Approval board", kind: "analysis",
      start_fen: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"});
    return board.id;
  })()`);
  assert.ok(board, "the board to write to was not created");

  // Grant board writes, so the policy stops asking.
  await waitFor(() => evaluate(`(() => {
    const button = [...document.querySelectorAll("button")].find(b => b.textContent.startsWith("Approvals"));
    button?.click();
    return !!button;
  })()`), "the Approvals button is missing");
  await waitFor(() => evaluate(`!!${boardWrite}`), "the board-write grant is missing");
  await evaluate(`${boardWrite}.click()`);
  await waitFor(async () => (await sessions()).some(session => (session.permissions_json || "").includes("board-write")), "the grant was not stored with the conversation");

  await send("please play e4");
  await waitFor(async () => {
    const written = await row(board);
    return written.revision === 2 && /"moves":\["e4"\]/.test(written.content_json || "");
  }, "the granted write did not apply");
  assert.equal(await evaluate('fetch("/api/ai/approvals").then(r => r.json()).then(v => v.pending.length)'), 0, "a granted write still asked for approval");

  // Revoked, the next write waits for a person again.
  assert.ok(await evaluate(`${boardWrite}?.checked`), "the grant is not shown as on");
  await evaluate(`${boardWrite}.click()`);
  await waitFor(async () => {
    const rows = await sessions();
    return rows.length > 0 && rows.every(session => !(session.permissions_json || "").includes("board-write"));
  }, "revoking did not remove the stored grant");
  target = await evaluate(`fetch("/api/boards/" + ${JSON.stringify(board)} + "/copy", {method: "POST", headers: {"content-type": "application/json"},
    body: JSON.stringify({title: "After revocation"})}).then(r => r.json()).then(copy => copy.id)`);
  await send("please play e4 after revocation");
  await waitFor(() => evaluate(`fetch("/api/ai/approvals").then(r => r.json())
    .then(data => data.pending.some(request => request.target_id === ${JSON.stringify(target)}))`), "a write after revocation was not queued for approval");
  assert.equal((await row(target)).revision, 1, "a write after revocation applied without approval");
  console.log("AI_SCOPES_PASS");
}, { width: 1500, height: 1000 })).catch(error => {
  console.error(error);
  console.log("AI_SCOPES_FAIL");
  process.exitCode = 1;
});
