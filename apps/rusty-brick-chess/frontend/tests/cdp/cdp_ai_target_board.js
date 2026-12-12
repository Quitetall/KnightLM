// The board set as a conversation's target is what its turns are about: the
// model reads the board's id, revision and moves from the context, its write
// lands on that board, and the Assistant's centre board shows the move as soon
// as it is applied. The model is scripted here, on RBC_CDP_PROVIDER_PORT (8100
// by default); the app's MODEL_URL must point at it.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { withProvider } = require("./mock_provider");

const START = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
let context = "";

// Writes to whatever board the context names, at the revision it names: a
// model that had to guess either would fail here.
function reply(say, { messages, sawTool }) {
  if (sawTool) {
    say.text("Played d5 on your board.");
    return say.end("stop");
  }
  context = messages.find(message => message.role === "system")?.content || "";
  const id = (context.match(/\[board\]\nid: (\S+)/) || [])[1];
  const revision = Number((context.match(/\[board\]\n[^[]*?revision: (\d+)/) || [])[1]);
  if (!id) {
    say.text("I see no board.");
    return say.end("stop");
  }
  say.toolCall("play_move", { board_id: id, move: "d5", expected_revision: revision }, "call_target");
  say.end("tool_calls");
}

withProvider(Number(process.env.RBC_CDP_PROVIDER_PORT || 8100), reply, () => withBrowser(async ({
  base, evaluate, clickText, setField, press, view, open,
}) => {
  const api = async (method, path, body) => {
    const response = await fetch(new URL(path, base), {
      method, headers: { "content-type": "application/json" }, body: body && JSON.stringify(body),
    });
    assert.ok(response.ok, `${method} ${path} returned ${response.status}`);
    return response.json();
  };
  const square = name => evaluate(`document.querySelector('.board-pane [data-square="${name}"]')?.getAttribute("aria-label") || ""`);

  await view("home");
  const stamp = Date.now();
  const workspace = await api("POST", "/api/workspaces", { title: "Target fixtures " + stamp, kind: "analysis" });
  let board = await api("POST", "/api/boards", { parent_kind: "workspace", parent_id: workspace.id, title: "Target " + stamp, start_fen: START });
  board = await api("PUT", `/api/boards/${board.id}`, { expected_revision: board.revision, content_json: JSON.stringify({ moves: ["d4"] }) });
  await api("POST", "/api/boards", { parent_kind: "workspace", parent_id: workspace.id, title: "Beside " + stamp, start_fen: START });
  const title = "Target chat " + stamp;
  const session = await api("POST", "/api/ai/sessions", { title, mode: "chat" });
  await api("POST", `/api/ai/sessions/${session.id}/target`, { board_id: board.id });
  await api("PUT", `/api/ai/sessions/${session.id}/permissions`, { in_app: ["board-write"] });

  await open("workbench", "assistant");
  await waitFor(() => evaluate(`[...document.querySelectorAll(".dock-tab")].some(tab => tab.textContent.includes(${JSON.stringify(title)}))`), "the conversation is not in the rail");
  await clickText(".dock-tab", await evaluate(`[...document.querySelectorAll(".dock-tab")].find(tab => tab.textContent.includes(${JSON.stringify(title)})).textContent.trim()`));

  // The centre board is the target board, not the Analysis position.
  await waitFor(() => evaluate(`document.querySelector(".assistant-target")?.textContent.includes(${JSON.stringify(board.title)})`), "the centre board does not name the target board");
  await waitFor(async () => /pawn/i.test(await square("d4")), "the centre board does not show the target's moves");

  await setField(".chat-input textarea", "play d5 here");
  await press(".chat-input button", "Send");
  await waitFor(() => evaluate('[...document.querySelectorAll(".chat-msg.assistant")].some(m => m.textContent.includes("Played d5"))'), "the turn did not finish");
  assert.ok(context.includes(`[board]\nid: ${board.id}\ntitle: ${board.title}\nrevision: ${board.revision}`), "the context does not name the target board: " + context);
  assert.ok(context.includes("[history]\n1. d4") && context.includes("[siblings]") && context.includes("Beside " + stamp),
    "the context lacks the board's moves or the boards beside it: " + context);

  const stored = await api("GET", `/api/boards/${board.id}`);
  assert.deepEqual(JSON.parse(stored.content_json).moves, ["d4", "d5"], "the write did not land on the target board");
  assert.equal(stored.revision, board.revision + 1);
  await waitFor(async () => /pawn/i.test(await square("d5")), "the centre board did not show the move the assistant played");
  console.log("AI_TARGET_BOARD_PASS");
}, { width: 1500, height: 1000 })).catch(error => {
  console.error(error);
  console.log("AI_TARGET_BOARD_FAIL");
  process.exitCode = 1;
});
