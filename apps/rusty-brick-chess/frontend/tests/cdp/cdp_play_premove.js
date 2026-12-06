// Premoves and keyboard replay on the Play board: while the machine thinks you
// can queue one move; it plays on your turn, Esc or right-click drops it, and
// ← / End step through the game.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { playHelpers } = require("./play");

withBrowser(async (ctx) => {
  const { evaluate, view } = ctx;
  const { status, game, openSetup, chooseAi, choose, start, move } = playHelpers(ctx);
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
      if (new URL(args[0].url || args[0], location.href).pathname.endsWith("/model-move")) {
        window.held += 1;
        await new Promise(resolve => { window.releaseModel = resolve; });
        window.held -= 1;
      }
      return response;
    };
  })()`);
  const premoveSquares = () => evaluate(`[...document.querySelectorAll('.play-board svg.shapes rect')].filter(r => (r.getAttribute("style") || "").includes("--hl-pre")).length`);
  const sans = async () => (await game(id)).moves.map(m => m.san);

  await move("e2", "e4");
  await waitFor(async () => (await evaluate("window.held")) === 1, "the machine's reply was not requested");
  await waitFor(() => evaluate(`!!document.querySelector(".play-board.premoving")`), "the board did not take premoves while the machine thinks");

  // Esc drops a queued premove; right-click drops it too.
  await move("g1", "f3");
  await waitFor(async () => (await premoveSquares()) === 2, "premove was not shown on its squares");
  await evaluate(`document.body.dispatchEvent(new KeyboardEvent("keydown", {key: "Escape", bubbles: true, cancelable: true}))`);
  await waitFor(async () => (await premoveSquares()) === 0, "Esc did not drop the premove");
  await move("b1", "c3");
  await waitFor(async () => (await premoveSquares()) === 2, "second premove was not shown");
  await evaluate(`document.querySelector(".play-board").dispatchEvent(new MouseEvent("contextmenu", {bubbles: true, cancelable: true, button: 2}))`);
  await waitFor(async () => (await premoveSquares()) === 0, "right-click did not drop the premove");
  // (The server may already hold the machine's reply; only the page is held.)
  assert.ok((await sans()).length <= 2, "a premove reached the server before the machine replied");

  // A black piece is not yours to premove.
  await move("e7", "e5");
  assert.equal(await premoveSquares(), 0, "an opponent's piece was premoved");

  // The premove plays itself once the machine has answered.
  await move("g1", "f3");
  await waitFor(async () => (await premoveSquares()) === 2, "premove was not shown on its squares");
  await evaluate("window.releaseModel()");
  // The server may already have the machine's next reply, so wait for at least 3.
  await waitFor(async () => (await sans()).length >= 3, "the premove did not play after the reply");
  assert.equal((await sans())[2], "Nf3", "the wrong premove was played");
  await waitFor(async () => (await evaluate("window.held")) === 1, "the machine was not asked for its next reply");
  await evaluate("window.releaseModel()");
  await waitFor(async () => (await status()) === "Your move", "the game did not come back to White");

  // ← steps back through the game, End returns to the live position.
  const pressed = () => evaluate(`document.querySelector('.scoresheet [aria-pressed="true"]')?.textContent.trim() || ""`);
  const all = await sans();
  await waitFor(async () => (await pressed()) === all[3], "the live move is not marked");
  const key = k => evaluate(`document.body.dispatchEvent(new KeyboardEvent("keydown", {key: ${JSON.stringify(k)}, bubbles: true, cancelable: true}))`);
  await key("ArrowLeft");
  await waitFor(async () => (await pressed()) === all[2], "ArrowLeft did not step back");
  await key("ArrowLeft");
  await waitFor(async () => (await pressed()) === all[1], "ArrowLeft did not step back twice");
  await key("End");
  await waitFor(async () => (await pressed()) === all[3], "End did not return to the live move");

  console.log("RBC_PLAY_PREMOVE_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_PLAY_PREMOVE_FAIL");
  process.exitCode = 1;
});
