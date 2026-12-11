// Premoves, arrows and keyboard replay on the Play board, as on Chess.com:
// while the machine thinks you can queue several moves; they play one per turn,
// Esc / right-click / the Cancel button drop them all; right-drag draws arrows
// and right-click marks squares, even while the board waits; ← / End replay.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { playHelpers } = require("./play");

withBrowser(async (ctx) => {
  const { command, evaluate, view, screenshot } = ctx;
  const { status, game, openSetup, chooseAi, choose, start, move, square } = playHelpers(ctx);
  await view("home");
  await openSetup();
  await chooseAi("bot");
  await choose("play-color", "white");
  const id = await start();
  await waitFor(async () => (await status()) === "Your move", "game did not wait for White");

  // Hold each machine reply in the page until the test lets it through.
  await evaluate(`(() => {
    const fetchOriginal = window.fetch.bind(window);
    window.held = 0;
    window.fetch = async (...args) => {
      const response = await fetchOriginal(...args);
      const path = new URL(args[0].url || args[0], location.href).pathname;
      if (path.endsWith("/move") && window.holdMove) {
        window.movesHeld = (window.movesHeld || 0) + 1;
        await new Promise(resolve => { window.releaseMove = resolve; });
        window.movesHeld -= 1;
      }
      if (path.endsWith("/model-move")) {
        window.held += 1;
        await new Promise(resolve => { window.releaseModel = resolve; });
        window.held -= 1;
      }
      return response;
    };
  })()`);
  const premoveSquares = () => evaluate(`document.querySelectorAll('.play-board [data-square][style*="--hl-pre"]').length`);
  const drawn = () => evaluate(`({arrows: document.querySelectorAll('.play-board svg.shapes line').length, circles: document.querySelectorAll('.play-board svg.shapes circle').length})`);
  const sans = async () => (await game(id)).moves.map(m => m.san);
  const center = sq => evaluate(`(() => { const r = document.querySelector('.play-board [data-square="${sq}"]').getBoundingClientRect(); return {x: r.left + r.width / 2, y: r.top + r.height / 2}; })()`);
  const right = async (from, to = from) => {
    const a = await center(from), b = await center(to);
    await command("Input.dispatchMouseEvent", { type: "mouseMoved", ...a });
    await command("Input.dispatchMouseEvent", { type: "mousePressed", ...a, button: "right", buttons: 2, clickCount: 1 });
    await command("Input.dispatchMouseEvent", { type: "mouseMoved", ...b, button: "right", buttons: 2 });
    await command("Input.dispatchMouseEvent", { type: "mouseReleased", ...b, button: "right", buttons: 0, clickCount: 1 });
  };
  const queuedText = () => evaluate(`document.querySelector(".premove-bar")?.textContent || ""`);

  await move("e2", "e4");
  await waitFor(async () => (await evaluate("window.held")) === 1, "the machine's reply was not requested");
  await waitFor(() => evaluate(`!!document.querySelector(".play-board.premoving")`), "the board did not take premoves while the machine thinks");

  // Arrows and marked squares while the machine thinks; a second right-click unmarks.
  await right("g1", "f3");
  await waitFor(async () => (await drawn()).arrows === 1, "right-drag did not draw an arrow");
  await right("d4");
  await waitFor(async () => (await drawn()).circles === 1, "right-click did not mark a square");
  await right("d4");
  await waitFor(async () => (await drawn()).circles === 0, "a second right-click did not unmark the square");

  // A premove clears the drawing; Esc drops the queue.
  await move("g1", "f3");
  await waitFor(async () => (await premoveSquares()) === 2, "premove was not shown on its squares");
  assert.equal((await drawn()).arrows, 0, "your move did not clear your arrows");
  await evaluate(`document.body.dispatchEvent(new KeyboardEvent("keydown", {key: "Escape", bubbles: true, cancelable: true}))`);
  await waitFor(async () => (await premoveSquares()) === 0, "Esc did not drop the premove");

  // Right-click drops the whole queue and marks nothing.
  await move("b1", "c3");
  await move("g1", "f3");
  await waitFor(async () => (await premoveSquares()) === 4 && /2/.test(await queuedText()), "two premoves were not queued: " + await queuedText());
  await screenshot("premove-queue");
  await right("h5");
  await waitFor(async () => (await premoveSquares()) === 0, "right-click did not drop the premoves");
  assert.equal((await drawn()).circles, 0, "the cancelling right-click also marked a square");

  // The Cancel button drops them too.
  await move("b1", "c3");
  await waitFor(() => evaluate(`!!document.querySelector(".premove-cancel")`), "no Cancel premoves button");
  await evaluate(`document.querySelector(".premove-cancel").click()`);
  await waitFor(async () => (await premoveSquares()) === 0 && !(await queuedText()), "the Cancel button did not drop the premoves");
  // (The server may already hold the machine's reply; only the page is held.)
  assert.ok((await sans()).length <= 2, "a premove reached the server before the machine replied");

  // A black piece is not yours to premove.
  await move("e7", "e5");
  assert.equal(await premoveSquares(), 0, "an opponent's piece was premoved");

  // Two premoves play out, one per turn: Nf3, then Bc4 (shown as played already).
  await move("g1", "f3");
  await move("f1", "c4");
  await waitFor(async () => (await premoveSquares()) === 4, "the second premove was not queued on the first");
  await evaluate("window.releaseModel()");
  await waitFor(async () => (await sans()).length >= 3, "the first premove did not play after the reply");
  assert.equal((await sans())[2], "Nf3", "the wrong premove was played first");
  await waitFor(async () => (await evaluate("window.held")) === 1, "the machine was not asked for its next reply");
  await waitFor(async () => (await premoveSquares()) === 2, "the second premove did not stay queued");
  await evaluate("window.releaseModel()");
  await waitFor(async () => (await sans()).length >= 5, "the second premove did not play");
  assert.equal((await sans())[4], "Bc4", "the second premove was not Bc4");
  await waitFor(async () => (await evaluate("window.held")) === 1, "the machine was not asked after the second premove");
  await evaluate("window.releaseModel()");
  await waitFor(async () => (await status()) === "Your move", "the game did not come back to White");
  assert.equal(await premoveSquares(), 0, "a premove was left over");

  // ← steps back through the game, End returns to the live position.
  const pressed = () => evaluate(`document.querySelector('.scoresheet [aria-pressed="true"]')?.textContent.trim() || ""`);
  const all = await sans();
  const last = all.length - 1;
  await waitFor(async () => (await pressed()) === all[last], "the live move is not marked");
  const key = k => evaluate(`document.body.dispatchEvent(new KeyboardEvent("keydown", {key: ${JSON.stringify(k)}, bubbles: true, cancelable: true}))`);
  await key("ArrowLeft");
  await waitFor(async () => (await pressed()) === all[last - 1], "ArrowLeft did not step back");
  await key("ArrowLeft");
  await waitFor(async () => (await pressed()) === all[last - 2], "ArrowLeft did not step back twice");
  await key("End");
  await waitFor(async () => (await pressed()) === all[last], "End did not return to the live move");

  // A piece picked up while the machine thinks stays picked up when the reply lands,
  // so the move being made carries on as an ordinary move.
  const legal = (await game(id)).legal_moves;
  const pawn = ["a3", "h3", "b3", "g3"].find(san => legal.includes(san));
  assert.ok(pawn, "no quiet pawn move to make: " + legal.join(" "));
  await move(pawn[0] + "2", pawn);
  await waitFor(async () => (await evaluate("window.held")) === 1, "the machine's reply was not requested");
  await waitFor(() => evaluate(`!!document.querySelector(".play-board.premoving")`), "the board did not take premoves");
  const selected = () => evaluate(`document.querySelector('.play-board [data-square].selected')?.dataset.square || ""`);
  await square("b1");
  await waitFor(async () => (await selected()) === "b1", "clicking the knight did not pick it up");
  // (The server may already hold the reply; the page shows it once released.)
  await evaluate("window.releaseModel()");
  await waitFor(async () => (await status()) === "Your move", "the machine's reply did not land");
  assert.equal(await selected(), "b1", "the machine's reply dropped the piece you were holding");
  const before = (await sans()).length;
  const to = await evaluate(`document.querySelector('.play-board [data-square].target, .play-board [data-square].capture')?.dataset.square || ""`);
  assert.ok(to, "the held knight shows no square to go to");
  await square(to);
  await waitFor(async () => (await sans()).length === before + 1, "the held knight's move was not played");
  assert.match((await sans())[before], /^N/, "the move played was not the knight's");

  // A premove made at once after your own move, while that move is still on its
  // way to the server: the board shows your move played and takes the premove.
  await waitFor(async () => (await evaluate("window.held")) === 1, "the machine was not asked after the knight");
  await evaluate("window.releaseModel()");
  await waitFor(async () => (await status()) === "Your move", "the game did not come back to White");
  const legalNow = (await game(id)).legal_moves;
  const pushes = ["a3", "h3", "b3", "g3", "a4", "h4", "b4", "g4"].filter(san => legalNow.includes(san));
  assert.ok(pushes.length >= 2, "no two quiet pawn moves to make: " + legalNow.join(" "));
  const [now, next] = [pushes[0], pushes.find(san => san[0] !== pushes[0][0])];
  await evaluate("window.holdMove = true");
  await move(now[0] + "2", now);
  await waitFor(async () => (await evaluate("window.movesHeld")) === 1, "your move was not sent");
  await waitFor(() => evaluate(`!!document.querySelector(".play-board.premoving")`), "the board did not take premoves while your move was on its way");
  await move(next[0] + "2", next);
  await waitFor(async () => (await premoveSquares()) === 2, "the premove made while your move was sent was not queued");
  await evaluate("window.holdMove = false; window.releaseMove()");
  await waitFor(async () => (await evaluate("window.held")) === 1, "the machine was not asked after your move");
  const played = (await sans()).length;
  await evaluate("window.releaseModel()");
  // It plays if the machine's reply left it legal; otherwise the queue is dropped.
  await waitFor(async () => (await sans()).length > played || ((await premoveSquares()) === 0 && (await status()) === "Your move"), "the premove neither played nor was dropped");
  const after = await game(id);
  if (after.moves.length > played) {
    assert.equal(after.moves[played].san, next, "the queued premove was not the one played");
  } else {
    assert.ok(!after.legal_moves.includes(next), "a legal premove was dropped");
  }

  console.log("RBC_PLAY_PREMOVE_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_PLAY_PREMOVE_FAIL");
  process.exitCode = 1;
});
