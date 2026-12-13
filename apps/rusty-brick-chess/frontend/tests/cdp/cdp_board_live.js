// A move the assistant plays on the board open in Analysis shows there at
// once: the strip's revision rises on the Assistant tab, and back on Analysis
// the board shows the move without the board being opened again. The model is
// scripted here, on a free port registered as a provider and picked in the
// composer, so the app's MODEL_URL does not matter.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { withProvider } = require("./mock_provider");

// Plays e5 on whatever board the context names, at the revision it names.
function reply(say, { url, messages, sawTool }) {
  if (url.endsWith("/models")) return say.json(200, { object: "list", data: [{ id: "fixture-live" }] });
  if (sawTool) {
    say.text("Played e5 on your board.");
    return say.end("stop");
  }
  const context = messages.find(message => message.role === "system")?.content || "";
  const id = (context.match(/\[board\]\nid: (\S+)/) || [])[1];
  const revision = Number((context.match(/\[board\]\n[^[]*?revision: (\d+)/) || [])[1]);
  if (!id) {
    say.text("I see no board.");
    return say.end("stop");
  }
  say.toolCall("play_move", { board_id: id, move: "e5", expected_revision: revision }, "call_live");
  say.end("tool_calls");
}

withProvider(0, reply, port => withBrowser(async ({
  base, evaluate, clickText, clickSquare, setField, press, view, open,
}) => {
  const api = async (method, path, body) => {
    const response = await fetch(new URL(path, base), {
      method, headers: { "content-type": "application/json" }, body: body && JSON.stringify(body),
    });
    assert.ok(response.ok, `${method} ${path} returned ${response.status}`);
    return response.json();
  };
  const workspaces = () => evaluate('fetch("/api/workspaces").then(r => r.json())');
  const boards = id => evaluate(`fetch("/api/workspaces/${id}/boards").then(r => r.json())`);
  const active = () => evaluate('document.querySelector(".board-chip.active")?.textContent.trim() || ""');
  const pawnOn = name => evaluate(`/pawn/i.test(document.querySelector('.recorded-board [data-square="${name}"]')?.getAttribute("aria-label") || "")`);

  // An Analysis tab on a stored board, with the person's first move on it.
  await view("home");
  await setField(".ws-new", "analysis", "change");
  await view("analysis");
  let workspace;
  await waitFor(async () => (workspace = (await workspaces())[0]?.id), "the tab's workspace was not saved");
  await press(".boards button", "New board");
  await waitFor(async () => (await boards(workspace)).length === 1 && (await active()).includes("r1"), "the new board did not open");
  const [board] = await boards(workspace);
  await clickSquare(".recorded-board", "e2");
  await clickSquare(".recorded-board", "e4");
  await waitFor(async () => (await active()).includes("r2"), "the person's move was not written");

  // A conversation aimed at that board, allowed to write it.
  const stamp = Date.now();
  const title = "Live board chat " + stamp;
  const session = await api("POST", "/api/ai/sessions", { title, mode: "chat" });
  await api("POST", `/api/ai/sessions/${session.id}/target`, { board_id: board.id });
  await api("PUT", `/api/ai/sessions/${session.id}/permissions`, { in_app: ["board-write"] });
  const provider = await api("POST", "/api/providers", { label: "Live fixture " + stamp, base_url: `http://127.0.0.1:${port}/v1` });
  await api("POST", `/api/providers/${provider.id}/models`);

  await open("workbench", "assistant");
  await waitFor(() => evaluate(`[...document.querySelectorAll(".dock-tab")].some(tab => tab.textContent.includes(${JSON.stringify(title)}))`), "the conversation is not in the rail");
  await clickText(".dock-tab", await evaluate(`[...document.querySelectorAll(".dock-tab")].find(tab => tab.textContent.includes(${JSON.stringify(title)})).textContent.trim()`));
  const reference = "provider:" + provider.id;
  await waitFor(() => evaluate(`[...document.querySelectorAll(".model-provider option")].some(o => o.value === ${JSON.stringify(reference)})`),
    "the composer does not offer the scripted provider");
  await evaluate(`(() => {
    const select = document.querySelector(".model-provider");
    select.value = ${JSON.stringify(reference)};
    select.dispatchEvent(new Event("change", {bubbles: true}));
  })()`);
  await waitFor(() => evaluate('document.querySelector(".model-override").value === "fixture-live"'), "picking the provider did not choose its model");

  await setField(".chat-input textarea", "play e5 here");
  await press(".chat-input button", "Send");
  await waitFor(() => evaluate('[...document.querySelectorAll(".chat-msg.assistant")].some(m => m.textContent.includes("Played e5"))'), "the turn did not finish");
  const stored = await api("GET", `/api/boards/${board.id}`);
  assert.deepEqual(JSON.parse(stored.content_json).moves, ["e4", "e5"], "the assistant's move did not land on the board");
  assert.equal(stored.revision, 3);

  // The strip on the Assistant tab follows the write without a reload.
  await waitFor(() => evaluate('[...document.querySelectorAll(".boards .board-chip")].some(chip => chip.textContent.includes("r3"))'),
    "the Assistant tab's strip did not show the new revision");

  // Back on Analysis the open board already shows the move.
  await open("workbench", "analysis");
  await waitFor(async () => (await active()).includes("r3"), "the open board's chip did not follow the write");
  await waitFor(() => pawnOn("e5"), "the assistant's move is not on the Analysis board");
  assert.ok(await pawnOn("e4"), "the person's move left the board");
  const after = await api("GET", `/api/boards/${board.id}`);
  assert.equal(after.revision, 3, "drawing the assistant's move wrote the board again");
  console.log("RBC_BOARD_LIVE_PASS");
}, { width: 1500, height: 1000 })).catch(error => {
  console.error(error);
  console.log("RBC_BOARD_LIVE_FAIL");
  process.exitCode = 1;
});
