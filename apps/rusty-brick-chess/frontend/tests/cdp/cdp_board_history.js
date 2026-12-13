// A board's history lists who changed it and when, and an old revision opens
// as a new board without changing the original or its history.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ evaluate, click, press, setField, view, clickSquare }) => {
  await view("home");
  const open = () => evaluate('fetch("/api/workspaces").then(r => r.json())');
  const boards = id => evaluate(`fetch("/api/workspaces/${id}/boards").then(r => r.json())`);
  const load = id => evaluate(`fetch("/api/boards/${id}").then(r => r.json())`);
  const moves = board => JSON.parse(board.content_json || "{}").moves || [];
  const rows = () => evaluate('[...document.querySelectorAll(".board-history .board-revision span")].map(row => row.textContent.trim())');
  const square = name => clickSquare(".recorded-board", name);

  await setField(".ws-new", "analysis", "change");
  await view("analysis");
  let workspace;
  await waitFor(async () => (workspace = (await open())[0]?.id), "the tab's workspace was not saved");
  await press(".boards button", "New board");
  await waitFor(async () => (await boards(workspace)).length === 1, "the board was not stored");
  const [board] = await boards(workspace);
  await square("e2");
  await square("e4");
  await waitFor(async () => (await load(board.id)).revision === 2, "the first move was not written");
  await square("e7");
  await square("e5");
  await waitFor(async () => (await load(board.id)).revision === 3, "the second move was not written");

  await click(".board-history-toggle");
  await waitFor(async () => (await rows()).length === 3, "the history does not list the three revisions");
  const listed = await rows();
  assert.deepEqual(listed.map(row => row.split(" · ")[0]), ["r3", "r2", "r1"]);
  assert.ok(listed.every(row => row.split(" · ")[1] === "You"), "the person's writes are not named: " + listed);
  assert.equal(await evaluate('document.querySelector(".board-history-toggle").getAttribute("aria-expanded")'), "true");

  // Open revision 2 as a copy.
  await evaluate('[...document.querySelectorAll(".board-revision")].find(row => row.textContent.includes("r2 ·")).querySelector("button").click()');
  await waitFor(async () => (await boards(workspace)).length === 2, "the old revision did not open as a board");
  const copy = (await boards(workspace)).find(item => item.id !== board.id);
  assert.deepEqual(moves(copy), ["e4"]);
  assert.ok(copy.title.endsWith("(r2)"), copy.title);
  await waitFor(() => evaluate('document.querySelector(".board-chip.active")?.textContent.includes("(r2)")'), "the copy did not open");
  const original = await load(board.id);
  assert.equal(original.revision, 3, "opening an old revision changed the board");
  assert.deepEqual(moves(original), ["e4", "e5"]);
  const history = await evaluate(`fetch("/api/boards/${board.id}/revisions").then(r => r.json())`);
  assert.equal(history.length, 3, "the board's history changed");
  console.log("RBC_BOARD_HISTORY_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_BOARD_HISTORY_FAIL");
  process.exitCode = 1;
});
