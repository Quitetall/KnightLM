// A person's moves on a stored board are saved to it, survive a reload, a
// locked board refuses them without losing the line, and opening a board
// never discards a line no board stores.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, press, setField, view, clickSquare }) => {
  await view("home");
  const workspaces = () => evaluate('fetch("/api/workspaces").then(r => r.json())');
  const boards = id => evaluate(`fetch("/api/workspaces/${id}/boards").then(r => r.json())`);
  const load = id => evaluate(`fetch("/api/boards/${id}").then(r => r.json())`);
  const moves = board => JSON.parse(board.content_json || "{}").moves || [];
  const active = () => evaluate('document.querySelector(".board-chip.active")?.textContent.trim() || ""');
  const square = name => clickSquare(".recorded-board", name);

  await setField(".ws-new", "analysis", "change");
  await view("analysis");
  let workspace;
  await waitFor(async () => (workspace = (await workspaces())[0]?.id), "the tab's workspace was not saved");
  await press(".boards button", "New board");
  await waitFor(async () => (await boards(workspace)).length === 1 && (await active()).includes("r1"), "the new board did not open");
  const [board] = await boards(workspace);

  // Each move is a revision of the open board.
  await square("e2");
  await square("e4");
  await waitFor(async () => (await load(board.id)).revision === 2, "the move was not written to the board");
  assert.deepEqual(moves(await load(board.id)), ["e4"]);
  await waitFor(async () => (await active()).includes("r2"), "the chip did not show the new revision");
  await square("e7");
  await square("e5");
  await waitFor(async () => moves(await load(board.id)).join(" ") === "e4 e5", "the second move was not written");
  const written = await load(board.id);
  assert.equal(written.revision, 3);
  const history = await evaluate(`fetch("/api/boards/${board.id}/revisions").then(r => r.json())`);
  assert.equal(history[0].actor, "person", "the write is the person's");

  // The line is the board's: a reload shows it again.
  await command("Page.reload");
  await view("analysis");
  await waitFor(async () => (await active()).includes("r3"), "the board did not reopen after a reload");
  await waitFor(() => evaluate('/pawn/i.test(document.querySelector(\'.recorded-board [data-square="e5"]\')?.getAttribute("aria-label") || "")'),
    "the board's line is not on screen after a reload");

  // A locked board refuses the move; the line stays and can be kept.
  await press(".boards button", "Lock");
  await waitFor(async () => (await load(board.id)).mutability === "locked", "the board did not lock");
  await waitFor(async () => (await active()).includes("locked"), "the chip does not say locked");
  await square("g1");
  await square("f3");
  await waitFor(() => evaluate('/locked/i.test(document.querySelector(".boards-msg")?.textContent || "")'), "the refusal was not shown");
  const kept = await load(board.id);
  assert.equal(kept.revision, 3, "a locked board's revision moved");
  assert.equal(moves(kept).join(" "), "e4 e5", "a locked board's moves changed");
  await waitFor(() => evaluate('!!document.querySelector(".board-keep-line")'), "no way to keep the refused line");
  await click(".board-keep-line");
  await waitFor(async () => (await boards(workspace)).length === 2, "the line was not kept as a board");
  const copy = (await boards(workspace)).find(item => item.id !== board.id);
  assert.equal(moves(copy).join(" "), "e4 e5 Nf3");
  assert.equal(copy.title, "1. e4 e5 2. Nf3");
  await waitFor(async () => (await active()).includes("1. e4 e5 2. Nf3"), "the kept line did not open");

  // A line on no board is kept before another board opens.
  await setField(".ws-new", "analysis", "change");
  let second;
  await waitFor(async () => (second = (await workspaces()).find(item => item.id !== workspace)?.id), "the second tab's workspace was not saved");
  await waitFor(() => evaluate('[...document.querySelectorAll(".boards button")].some(b => b.textContent.trim() === "New board" && !b.disabled)'), "the second tab's strip is not ready");
  await square("d2");
  await square("d4");
  await waitFor(() => evaluate('!!document.querySelector(".board-keep-line")'), "the unsaved line is not offered for keeping");
  await press(".boards button", "New board");
  await waitFor(async () => (await boards(second)).length === 2, "opening a new board lost the unsaved line");
  const lines = (await boards(second)).map(item => moves(item).join(" "));
  assert.ok(lines.includes("d4"), "the unsaved line was not kept: " + JSON.stringify(lines));

  // A position loaded over an open board leaves the board as stored, and a
  // line played from that position is kept from it, not from the start.
  await setField(".ws-new", "analysis", "change");
  let third;
  await waitFor(async () => (third = (await workspaces()).find(item => item.id !== workspace && item.id !== second)?.id), "the third tab's workspace was not saved");
  await waitFor(() => evaluate('[...document.querySelectorAll(".boards button")].some(b => b.textContent.trim() === "New board" && !b.disabled)'), "the third tab's strip is not ready");
  await press(".boards button", "New board");
  await waitFor(async () => (await boards(third)).length === 1 && (await active()).includes("r1"), "the third tab's board did not open");
  const [plain] = await boards(third);
  await square("e2");
  await square("e4");
  await waitFor(async () => (await load(plain.id)).revision === 2, "the move was not written to the third tab's board");
  const rookEnding = "8/8/8/8/8/2k5/5R2/7K w - - 0 1";
  await setField(".recorded-board .load input", rookEnding);
  await click(".recorded-board .load button");
  await waitFor(() => evaluate(`document.querySelector(".recorded-board .fen-line code")?.textContent === "${rookEnding}"`), "the position did not load");
  await waitFor(() => evaluate('/another position/i.test(document.querySelector(".boards-msg")?.textContent || "")'), "leaving the board was not shown");
  assert.ok(await evaluate('!document.querySelector(".board-chip.active")'), "the board still looks open");
  await square("f2");
  await square("f8");
  await waitFor(() => evaluate('!!document.querySelector(".board-keep-line")'), "the line from the loaded position is not offered for keeping");
  const untouched = await load(plain.id);
  assert.equal(untouched.revision, 2, "loading a position wrote the board");
  assert.deepEqual(moves(untouched), ["e4"]);
  await click(".board-keep-line");
  await waitFor(async () => (await boards(third)).length === 2, "the line from the loaded position was not kept");
  const fromRook = (await boards(third)).find(item => item.id !== plain.id);
  assert.equal(fromRook.start_fen, rookEnding, "the kept line lost its start position");
  assert.deepEqual(moves(fromRook), ["Rf8"]);
  assert.equal(fromRook.title, "1. Rf8");
  console.log("RBC_BOARD_PERSIST_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_BOARD_PERSIST_FAIL");
  process.exitCode = 1;
});
