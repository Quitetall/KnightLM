// A board chosen as the Assistant's target, and a write to it that appears in an
// already open approval panel and applies only on approval; then a write an MCP
// client asks for, counted on the closed Approvals button; and the history of
// both in the panel's audit log. The model is
// scripted here, on RBC_CDP_PROVIDER_PORT (8100 by default); the app's
// MODEL_URL must point at it.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { withProvider } = require("./mock_provider");

// The board the model asks to write to, once the test has made it.
let target;

function reply(say, { sawTool }) {
  if (sawTool) {
    say.text("I requested the move.");
    return say.end("stop");
  }
  say.toolCall("play_move", { board_id: target, move: "e4", expected_revision: 1 }, "call_play");
  say.end("tool_calls");
}

withProvider(Number(process.env.RBC_CDP_PROVIDER_PORT || 8100), reply, () => withBrowser(async ({
  base, evaluate, click, press, setField, view, open,
}) => {
  const chips = 'document.querySelectorAll(".board-chip")';
  const readBoard = async id => {
    const board = await evaluate(`fetch("/api/boards/" + ${JSON.stringify(id)}).then(r => r.json())`);
    return { revision: board.revision, moves: JSON.parse(board.content_json || "{}").moves ?? [], content: board.content_json };
  };

  await view("home");
  await open("workbench", "assistant");
  await press("button", "New chat");
  await waitFor(() => evaluate('!!document.querySelector(".chat-input textarea") && !!localStorage.getItem("rbc.ai.session")'), "New chat did not open");
  const session = await evaluate('localStorage.getItem("rbc.ai.session")');

  // An analysis tab with two boards; the second becomes the Assistant's target.
  await evaluate(`(() => {
    const picker = document.querySelector(".ws-new");
    picker.value = "analysis";
    picker.dispatchEvent(new Event("change", {bubbles: true}));
  })()`);
  await view("analysis");
  let workspace;
  await waitFor(async () => (workspace = await evaluate('fetch("/api/workspaces").then(r => r.json()).then(rows => rows[0]?.id)')), "the analysis workspace was not saved");
  const boards = () => evaluate(`fetch("/api/workspaces/" + ${JSON.stringify(workspace)} + "/boards").then(r => r.json())`);
  for (let count = 1; count <= 2; count++) {
    await press(".boards button", "New board");
    await waitFor(async () => (await boards()).length === count && await evaluate(`${chips}.length === ${count}`), "a new board did not show");
  }
  const [boardA, boardB] = await boards();
  target = boardB.id;
  await evaluate(`${chips}[1].click()`);
  await waitFor(() => evaluate(`${chips}[1]?.classList.contains("active") && !document.querySelector(".board-set-target")?.disabled`), "the target control is unavailable");
  await click(".board-set-target");
  await waitFor(() => evaluate(`${chips}[1]?.classList.contains("target")`), "the chosen target did not stick");
  await waitFor(() => evaluate(`fetch("/api/ai/sessions/" + ${JSON.stringify(session)}).then(r => r.json())
    .then(stored => stored.target_board_id === ${JSON.stringify(boardB.id)})`), "the conversation did not keep board B as its target");
  await evaluate(`${chips}[0].click()`);
  await waitFor(() => evaluate('!!document.querySelector(".board-target-badge")'), "no badge says the target is another board");
  await click(".board-target-badge");
  await waitFor(() => evaluate(`${chips}[1]?.classList.contains("active") && !document.querySelector(".board-target-badge")`), "the badge did not bring board B forward");

  // The write waits in the open panel until it is approved.
  await open("workbench", "assistant");
  await waitFor(() => evaluate('!!document.querySelector(".chat-input textarea")'), "the conversation did not come back");
  await waitFor(() => evaluate(`(() => {
    const button = [...document.querySelectorAll("button")].find(b => b.textContent.trim().startsWith("Approvals"));
    button?.click();
    return !!button;
  })()`), "the Approvals button is missing");
  await waitFor(() => evaluate('document.querySelector(".approval-queue")?.textContent.includes("Nothing is waiting for you")'), "the empty queue does not say so");
  await setField(".chat-input textarea", "Please play e4");
  await press(".chat-input button", "Send");
  await waitFor(() => evaluate(`fetch("/api/ai/approvals").then(r => r.json()).then(data => data.pending.some(approval =>
    approval.tool === "play_move" && approval.target_id === ${JSON.stringify(target)}))`), "the write was not queued");
  const before = await readBoard(target);
  assert.ok(before.revision === 1 && before.moves.length === 0, "the board changed before approval: " + JSON.stringify(before));
  await waitFor(() => evaluate('document.querySelector(".approval-row .tool-chip")?.textContent.trim() === "play_move"'), "the queued write did not appear in the open panel");
  await press(".approval-row button", "Approve");
  await waitFor(() => evaluate(`(() => {
    const queue = document.querySelector(".approval-queue");
    return queue && !queue.querySelector(".approval-row") && queue.textContent.includes("applied · played e4");
  })()`), "the approval did not report the move it applied");
  const after = await readBoard(target);
  assert.ok(after.revision === 2 && JSON.stringify(after.moves) === '["e4"]', "approval did not play e4: " + JSON.stringify(after));
  const other = await readBoard(boardA.id);
  assert.ok(other.revision === boardA.revision && other.content === boardA.content_json, "the other board changed");

  // An MCP client's write is counted on the closed button, with nothing on
  // screen asking for the queue.
  const approvalsButton = '[...document.querySelectorAll("button")].find(b => b.textContent.trim().startsWith("Approvals"))';
  const counted = () => evaluate(`Number((${approvalsButton}?.textContent.match(/\\((\\d+)\\)/) || [])[1])`);
  await evaluate(`${approvalsButton}.click()`);
  await waitFor(() => evaluate('!document.querySelector(".approval-queue")'), "the approval panel did not close");
  const waiting = await counted();
  const { token } = await (await fetch(new URL("/api/mcp/config", base))).json();
  const asked = await (await fetch(new URL("/mcp", base), {
    method: "POST",
    headers: { "content-type": "application/json", authorization: "Bearer " + token },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call",
      params: { name: "play_move", arguments: { board_id: boardA.id, move: "d4", expected_revision: boardA.revision } } }),
  })).json();
  assert.equal(asked.result?.structuredContent?.code, "approval_required", "the MCP write was not queued: " + JSON.stringify(asked));
  await waitFor(async () => await counted() === waiting + 1, "the closed Approvals button did not count the MCP request");
  assert.ok(await evaluate('!document.querySelector(".approval-queue")'), "the count needed the panel open");

  // The panel's history lists what was asked and answered, newest first.
  await evaluate(`${approvalsButton}.click()`);
  await waitFor(() => evaluate('!!document.querySelector(".approval-history")'), "the approval panel has no history");
  await evaluate('document.querySelector(".approval-history summary").click()');
  const audit = () => evaluate('[...document.querySelectorAll(".audit-row")].map(row => row.textContent.replace(/\\s+/g, " "))');
  await waitFor(async () => (await audit()).length >= 3, "the history did not load");
  const rows = await audit();
  assert.match(rows[0], /MCP agent · play_move · asked to run/, "the MCP request is not the newest row: " + rows[0]);
  assert.ok(rows.some(row => /Assistant · play_move · approved/.test(row)), "the approved in-app write is not listed: " + rows.join(" | "));
  console.log("AI_APPROVALS_PASS");
}, { width: 1500, height: 1000 })).catch(error => {
  console.error(error);
  console.log("AI_APPROVALS_FAIL");
  process.exitCode = 1;
});
