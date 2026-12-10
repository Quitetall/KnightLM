// Game Review with a real Stockfish: the verdict on a known mating game, stepping
// through it (keys, scoresheet, graph, key moments), your own line, the tab
// surviving a reload, and reviewing a game straight from Play.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { playHelpers } = require("./play");

withBrowser(async (ctx) => {
  const { command, evaluate, click, clickText, destination, view, screenshot } = ctx;
  await view("home");
  const game = await evaluate(`(async () => {
    await fetch("/api/settings", {method:"PUT",headers:{"content-type":"application/json"},body:JSON.stringify({depth:8})});
    const pgn = '[White "Ann"]\\n[Black "Bob"]\\n[Result "0-1"]\\n\\n1. f3 e5 2. g4 Qh4# 0-1';
    const r = await fetch("/api/games", {method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify({pgn})});
    return (await r.json()).imported?.[0];
  })()`);
  assert.ok(game, "could not seed the game");
  await evaluate(`window.reports = 0`);
  await command("Page.reload");
  await view("home");
  await evaluate(`(() => {
    window.reports = 0;
    const original = window.fetch.bind(window);
    window.fetch = (...args) => {
      if (/\\/report(\\?|$)/.test(args[0].url || args[0])) window.reports += 1;
      return original(...args);
    };
  })()`);

  const text = sel => evaluate(`document.querySelector(${JSON.stringify(sel)})?.textContent.trim() || ""`);
  const at = () => evaluate(`document.querySelector(".review-sheet [aria-current]")?.dataset.ply || "0"`);
  const key = k => evaluate(`document.body.dispatchEvent(new KeyboardEvent("keydown", {key: ${JSON.stringify(k)}, bubbles: true, cancelable: true}))`);
  const piece = sq => evaluate(`!!document.querySelector('.review [data-square="${sq}"] svg')`);
  const square = async (root, name) => {
    const p = await evaluate(`(() => { const r = document.querySelector('${root} [data-square="${name}"]').getBoundingClientRect(); return {x: r.left + r.width / 2, y: r.top + r.height / 2}; })()`);
    for (const type of ["mousePressed", "mouseReleased"]) await command("Input.dispatchMouseEvent", { type, ...p, button: "left", clickCount: 1 });
  };
  const move = async (from, to) => { await square(".review", from); await square(".review", to); };
  const cell = (label, side) => evaluate(`Number(document.querySelector('.review-table [data-label="${label}"] td:nth-of-type(${side === "white" ? 1 : 2})')?.textContent)`);
  const accuracy = side => evaluate(`parseInt(document.querySelector('[data-accuracy="${side}"]')?.textContent)`);

  // Library game -> Analysis -> Review.
  await destination("workbench");
  await click('[data-open-view="database"]');
  await view("database");
  await waitFor(() => evaluate(`!!document.querySelector('[data-game-id="${game}"]')`), "game not listed");
  await click(`[data-game-id="${game}"]`);
  await view("analysis");
  await waitFor(() => evaluate(`[...document.querySelectorAll(".review-open")].some(b => b.offsetParent)`), "Analysis has no Review button");
  await evaluate(`[...document.querySelectorAll(".review-open")].find(b => b.offsetParent).click()`);
  await waitFor(() => evaluate(`!!document.querySelector(".review .review-sheet [data-ply='4']")`), "the review did not open");
  await waitFor(() => evaluate(`!!document.querySelector('[data-accuracy="white"]')`), "the engine's verdict did not arrive");

  // 2.g4 allows mate: a blunder of White's. 2...Qh4# is best and costs Black nothing.
  assert.ok(await cell("blunder", "white") >= 1, "2.g4 was not counted as White's blunder");
  assert.equal(await cell("blunder", "black"), 0, "Black was given a blunder");
  assert.ok(await accuracy("black") >= 80, "delivering mate hurt Black's accuracy: " + await accuracy("black"));
  assert.ok(await accuracy("white") < await accuracy("black"), "White's blunder did not show in the accuracy");
  assert.match(await text(".review-coach"), /2\.g4/, "the coach did not name the turning point");

  // The side pane: the move on top, Overview / Moves tabs below, never taller
  // than the window; the graph sits under the board.
  const side = await evaluate(`(() => {
    const s = document.querySelector(".review-side").getBoundingClientRect();
    const pane = id => !document.getElementById("review-pane-" + id)?.hidden;
    return {bottom: s.bottom, vh: innerHeight, tabs: [...document.querySelectorAll(".review-tab")].map(t => t.dataset.reviewTab),
      overview: pane("overview"), moves: pane("moves"), graphUnderBoard: !!document.querySelector(".review-stage .review-graph")};
  })()`);
  // Ask joins them only when a model is set up in Settings.
  assert.deepEqual(side.tabs.slice(0, 2), ["overview", "moves"], "side tabs: " + side.tabs);
  assert.ok(side.overview && !side.moves, "Overview is not the open tab");
  assert.ok(side.bottom <= side.vh + 1, "the side pane runs past the window: " + side.bottom + " > " + side.vh);
  assert.ok(side.graphUnderBoard, "the graph is not under the board");
  await screenshot("review-overview");
  await click('[data-review-tab="moves"]');
  await waitFor(() => evaluate(`!document.getElementById("review-pane-moves").hidden && document.getElementById("review-pane-overview").hidden`), "the Moves tab did not open");
  await screenshot("review-moves");
  assert.equal(await at(), "0", "the review did not start at the beginning");

  // Stepping: keys, the scoresheet, a key moment, the graph.
  await key("ArrowRight");
  await waitFor(async () => (await at()) === "1" && await piece("f3"), "ArrowRight did not play 1.f3");
  await click('.review-sheet [data-ply="2"]');
  await waitFor(async () => (await at()) === "2" && await piece("e5"), "the scoresheet did not go to 1...e5");
  await click('[data-moment="2"]');
  await waitFor(async () => (await at()) === "3" && await piece("g4"), "the key moment did not go to 2.g4");
  assert.match(await text(".review-now"), /Blunder/, "2.g4 is not badged a blunder");
  assert.match(await text(".review-now"), /Best was/, "the better move is not named");
  await waitFor(() => evaluate(`document.querySelectorAll(".review svg.shapes line").length === 1`), "no arrow for the better move");
  // The arrow starts on its piece: the drawing layer lines up with the squares beside the eval bar.
  const off = await evaluate(`(() => {
    const layer = document.querySelector(".review svg.shapes").getBoundingClientRect();
    const board = document.querySelector(".review .board").getBoundingClientRect();
    return Math.max(Math.abs(layer.left - board.left), Math.abs(layer.width - board.width));
  })()`);
  assert.ok(off < 1.5, "arrows are " + off + "px off the board");
  await screenshot("review-blunder");
  const right = await evaluate(`(() => { const g = document.querySelector(".review-graph"); g.scrollIntoView({block: "center"}); const r = g.getBoundingClientRect(); return {x: r.right - 2, y: r.top + r.height / 2}; })()`);
  for (const type of ["mousePressed", "mouseReleased"]) await command("Input.dispatchMouseEvent", { type, ...right, button: "left", clickCount: 1 });
  await waitFor(async () => (await at()) === "4", "clicking the end of the graph did not go to the last move");
  assert.match(await text(".review-now"), /Qh4#/);
  assert.match(await text(".review-now"), /Best/, "the mating move is not badged best");
  await key("Home");
  await waitFor(async () => (await at()) === "0", "Home did not go to the start");

  // Your own line, and back; the game's own move just steps on.
  await move("e2", "e4");
  await waitFor(async () => /e4/.test(await text(".review-line")), "a move did not start your own line");
  await key("Escape");
  await waitFor(async () => !(await text(".review-line")) && await piece("e2"), "Esc did not return to the game");
  await move("d2", "d4");
  await waitFor(() => evaluate(`!!document.querySelector('[data-review-go="back"]')`), "no way back from your line");
  await click('[data-review-go="back"]');
  await waitFor(async () => !(await text(".review-line")) && await piece("d2"), "Back to the game did not return");
  await move("f2", "f3");
  await waitFor(async () => (await at()) === "1", "the game's own move did not step on");
  assert.equal(await text(".review-line"), "", "the game's own move started a line");

  // Leaving and coming back reuses the verdict; the New tab card finds the same tab.
  assert.equal(await evaluate("window.reports"), 1, "the engine ran more than once");
  await destination("home");
  await view("home");
  await destination("workbench");
  await click('[data-open-view="review"]');
  await waitFor(() => evaluate(`!!document.querySelector('[data-accuracy="white"]')`), "the review did not come back");
  assert.equal(await evaluate("window.reports"), 1, "coming back ran the engine again");
  const tabs = () => evaluate(`document.querySelectorAll(".ws-kind.kind-review").length`);
  assert.equal(await tabs(), 1, "one game has more than one review tab");
  await command("Page.reload");
  await waitFor(() => evaluate(`!!document.querySelector(".review .review-sheet [data-ply='4']")`), "the review tab did not survive a reload");
  assert.equal(await tabs(), 1, "the reload changed the review tabs");
  await screenshot("review-start");

  // From Play: a finished game is saved once and reviewed.
  const { status, game: match, openSetup, chooseAi, choose, start, move: playMove } = playHelpers(ctx);
  await openSetup();
  await chooseAi("bot");
  await choose("play-color", "white");
  const id = await start();
  await waitFor(async () => (await status()) === "Your move", "game did not wait for White");
  await playMove("e2", "e4");
  await waitFor(async () => (await match(id)).moves.length >= 2 && (await status()) === "Your move"
    && await evaluate(`document.querySelector(".match-resign")?.disabled === false`), "the bot did not reply");
  const count = () => evaluate(`fetch("/api/games").then(r => r.json()).then(g => (g.games || g).length)`);
  const before = await count();
  await click(".match-resign");
  await waitFor(() => evaluate(`!!document.querySelector(".match-review")`), "no Review button on the finished game");
  // A finished game saves itself; the button says so.
  await waitFor(() => evaluate(`document.querySelector(".match-save")?.disabled`), "the finished game did not save itself");
  await waitFor(async () => (await count()) === before + 1, "the finished game is not in the Library");
  await click(".match-review");
  await waitFor(() => evaluate(`!!document.querySelector(".review .review-sheet [data-ply='2']")`), "Play did not open the review");
  await waitFor(() => evaluate(`!!document.querySelector('[data-accuracy="white"]')`), "the Play game got no verdict");
  assert.equal(await count(), before + 1, "the Play game was saved more than once");
  assert.equal(await tabs(), 2, "the Play game did not get a review tab of its own");

  console.log("RBC_REVIEW_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_REVIEW_FAIL");
  process.exitCode = 1;
});
