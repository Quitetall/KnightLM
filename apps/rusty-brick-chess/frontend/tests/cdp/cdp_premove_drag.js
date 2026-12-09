// Premoves the way players make them, by dragging, against the test bot:
// - a dragged premove plays once the machine has replied;
// - a reply that lands while you still hold a piece leaves the piece in your
//   hand: dropped, it plays, and no floating copy stays on the board;
// - a premove need not be legal yet: castling, and a capture onto a square
//   that is empty now, are taken;
// - the piece that just moved is drawn at full strength: the last-move tint
//   sits on its square, under it.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { playHelpers } = require("./play");

withBrowser(async (ctx) => {
  const { command, evaluate, view, screenshot } = ctx;
  const { status, game, openSetup, chooseAi, choose, start } = playHelpers(ctx);
  await view("home");
  await openSetup();
  await chooseAi("bot");
  await choose("play-color", "white");
  const id = await start();
  await waitFor(async () => (await status()) === "Your move", "game did not wait for White");

  // Hold each machine reply in the page until the test lets it through. (The
  // server has moved already; only the page waits.)
  await evaluate(`(() => {
    const fetchOriginal = window.fetch.bind(window);
    window.held = 0;
    window.fetch = async (...args) => {
      const response = await fetchOriginal(...args);
      if (new URL(args[0].url || args[0], location.href).pathname.endsWith("/model-move")) {
        window.held += 1;
        await new Promise(resolve => { window.releaseModel = resolve; });
        window.held -= 1;
      }
      return response;
    };
  })()`);
  const center = sq => evaluate(`(() => { const r = document.querySelector('.play-board [data-square="${sq}"]').getBoundingClientRect(); return {x: r.left + r.width / 2, y: r.top + r.height / 2}; })()`);
  const press = async (sq) => {
    const a = await center(sq);
    await command("Input.dispatchMouseEvent", { type: "mouseMoved", ...a });
    await command("Input.dispatchMouseEvent", { type: "mousePressed", ...a, button: "left", buttons: 1, clickCount: 1 });
    return a;
  };
  const glide = async (a, b, from, to) => {
    for (let i = from; i <= to; i++) {
      await command("Input.dispatchMouseEvent", { type: "mouseMoved", x: a.x + (b.x - a.x) * i / 6, y: a.y + (b.y - a.y) * i / 6, button: "left", buttons: 1 });
    }
  };
  const drop = b => command("Input.dispatchMouseEvent", { type: "mouseReleased", ...b, button: "left", buttons: 0, clickCount: 1 });
  const drag = async (from, to) => {
    const a = await press(from), b = await center(to);
    await glide(a, b, 1, 6);
    await drop(b);
  };
  const sans = async () => (await game(id)).moves.map(m => m.san);
  const release = () => evaluate(`window.releaseModel?.(); true`);
  const held = () => waitFor(async () => (await evaluate("window.held")) === 1, "the machine's reply was not requested");
  const yourMove = label => waitFor(async () => (await status()) === "Your move", label);
  const premoved = () => evaluate(`[...document.querySelectorAll('.play-board [data-square][style*="--hl-pre"]')].map(e => e.dataset.square).sort().join(" ")`);
  const ghostShown = () => evaluate(`[...document.querySelectorAll(".play-board .drag-ghost")].some(g => getComputedStyle(g).display !== "none")`);

  await drag("e2", "e4");
  await waitFor(async () => (await sans())[0] === "e4", "a dragged move was not played");
  await held();
  await waitFor(() => evaluate(`!!document.querySelector(".play-board.premoving")`), "the board does not take premoves");

  // A dragged premove plays after the reply.
  await drag("g1", "f3");
  await waitFor(async () => (await premoved()) === "f3 g1", "the dragged premove was not queued: " + await premoved());
  await release();
  await waitFor(async () => (await sans())[2] === "Nf3", "the dragged premove did not play after the reply: " + JSON.stringify(await sans()));
  await held();
  await release();
  await yourMove("the machine did not reply to the premove");

  // The reply lands while a piece is still in your hand.
  await drag("d2", "d3");
  await waitFor(async () => (await sans())[4] === "d3", "d3 was not played");
  await held();
  const a = await press("f1"), b = await center("e2");
  await glide(a, b, 1, 3);
  await release();
  await yourMove("no reply while dragging");
  await new Promise(r => setTimeout(r, 300));
  await glide(a, b, 4, 6);
  await drop(b);
  await waitFor(async () => (await sans())[6] === "Be2", "the piece held through the reply did not play when dropped: " + JSON.stringify(await sans()));
  await waitFor(async () => !(await ghostShown()), "a floating piece was left on the board");
  await held();

  // Castling as a premove, queued while the machine thinks; it plays after the reply.
  await drag("e1", "g1");
  await waitFor(async () => (await premoved()) === "e1 g1", "castling was not taken as a premove: " + await premoved());
  assert.ok(await evaluate(`document.querySelector('.play-board [data-square="f1"]').getAttribute("aria-label").includes("rook")`), "the premove board did not bring the rook");
  await release();
  await waitFor(async () => (await sans())[8] === "O-O", "the castling premove did not play: " + JSON.stringify(await sans()));
  await held();

  // A capture onto a square that is empty now is taken as a premove.
  assert.equal(await evaluate(`document.querySelector('.play-board [data-square="b3"]').getAttribute("aria-label")`), "b3, empty");
  await drag("c2", "b3");
  await waitFor(async () => (await premoved()) === "b3 c2", "a capture onto an empty square was not taken: " + await premoved());
  await evaluate(`document.querySelector(".premove-cancel").click(); true`);
  await waitFor(async () => (await premoved()) === "", "the premove was not cancelled");

  // The piece that just moved is not washed out by the last-move tint.
  assert.equal(await evaluate(`document.querySelectorAll('.play-board svg.shapes rect').length`), 0, "a highlight is drawn over the pieces");
  assert.equal(await evaluate(`document.querySelectorAll('.play-board [data-square][style*="--hl-last"]').length`), 2, "the last move is not tinted on its squares");
  await release();
  await yourMove("no reply after castling");
  await screenshot("after-premoves");
  console.log("RBC_PREMOVE_DRAG_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_PREMOVE_DRAG_FAIL");
  process.exitCode = 1;
});
