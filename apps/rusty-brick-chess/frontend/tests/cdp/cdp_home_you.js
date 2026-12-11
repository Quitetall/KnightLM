// "Your chess" on Home with a real Stockfish: nothing until a game is yours, then
// the last game, the record and openings, a mistake solved as a puzzle (and gone
// after a reload), the study you are in, and an unfinished game resumed.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { playHelpers } = require("./play");

withBrowser(async (ctx) => {
  const { command, evaluate, click, destination, view, screenshot } = ctx;
  const { openSetup, opponent, choose, start, move: playMove, status } = playHelpers(ctx);
  const has = sel => evaluate(`!!document.querySelector(${JSON.stringify(sel)})`);
  const text = sel => evaluate(`document.querySelector(${JSON.stringify(sel)})?.textContent.trim() || ""`);
  const home = async () => { await destination("home"); await view("home"); };
  const reload = async () => {
    await evaluate("window.beforeReload = true");
    await command("Page.reload");
    await waitFor(() => evaluate('!window.beforeReload && document.querySelector("main")?.dataset.view'), "no reload");
    await home();
  };

  await view("home");
  await waitFor(() => has('.home [data-home="nobody"]'), "an empty Home does not say what to do");
  await click('[data-home="nobody"] button');
  assert.ok(await evaluate('document.querySelector(".home details").open'), "Choose your player did not open the profile");

  const game = await evaluate(`(async () => {
    const post = (url, body) => fetch(url, {method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify(body)}).then(r => r.json());
    const add = async (white, black, result, moves) => (await post("/api/games", {pgn:
      '[White "' + white + '"]\\n[Black "' + black + '"]\\n[Result "' + result + '"]\\n\\n' + moves + ' ' + result})).imported[0];
    await add("Ann", "Cal", "1-0", "1. d4 d5");
    const won = await add("Bob", "You", "0-1", "1. f3 e5 2. g4 Qh4#");
    const lost = await add("You", "Bob", "0-1", "1. f3 e5 2. g4 Qh4#");
    for (const id of [won, lost]) if (!(await fetch("/api/games/" + id + "/report?depth=8")).ok) throw new Error("no report");
    const study = await post("/api/studies", {title: "My endgames", description_md: ""});
    await post("/api/studies/" + study.id + "/chapters", {title: "Lucena", start_fen: "8/8/8/8/8/8/8/K1k5 w - - 0 1"});
    return lost;
  })()`);
  await reload();
  await waitFor(() => has('[data-home="last"]'), "your last game is missing");
  assert.match(await text('[data-home="last"]'), /lost to Bob/);
  assert.equal(await evaluate('document.querySelectorAll("[data-home=last] dd").length'), 2, "the review's accuracy did not last");
  assert.match(await text('[data-home="form"] .home-record'), /1\s*won.*0\s*drawn.*1\s*lost/);
  assert.ok(await has(".home-chart polyline"), "no accuracy line for two reviewed games");
  assert.match(await text('[data-home="openings"]'), /Barnes/, "your openings are missing");

  // As in the mockup: with no game to resume, the lead card is your last game's
  // board; Last game lists your moves' labels; puzzles sit three across; Home has
  // no workspace tabs above it.
  await waitFor(() => has('[data-home="last-hero"] .home-still [data-square]'), "the lead card does not show your last game");
  assert.match(await text('[data-home="last-hero"]'), /lost to Bob/);
  assert.ok(await has('[data-home="last-hero"] [data-home="review-last"]'), "no Review last game");
  assert.match(await text('[data-home="last"] .home-counts'), /\d+ (best moves?|inaccurac(y|ies)), .*blunders?/);
  const thirds = await evaluate(`(() => { const grid = document.querySelector(".home-puzzles .home-cards").getBoundingClientRect(); const card = document.querySelector(".home-puzzle").getBoundingClientRect(); return card.width / grid.width; })()`);
  assert.ok(thirds > 0.28 && thirds < 0.36, "a puzzle is not a third of the row: " + thirds);
  assert.equal(await evaluate('getComputedStyle(document.querySelector(".workspaces")).display'), "none", "the workspace tabs show on Home");

  // A mistake becomes a puzzle: a wrong move is taken back, the engine's move solves it.
  const you = await evaluate('fetch("/api/you").then(r => r.json())');
  const puzzle = you.mistakes.find(m => m.game_id === game);
  assert.ok(puzzle && puzzle === you.mistakes[0], "2.g4 is not among your mistakes: " + JSON.stringify(you.mistakes));
  const before = await evaluate('document.querySelectorAll("[data-home=solve]").length');
  await screenshot("home-you");
  await click('[data-home="solve"]');
  const state = () => evaluate('document.querySelector(".home-solver")?.dataset.state');
  await waitFor(async () => (await state()) === "waiting", "the puzzle did not open");
  const square = async name => {
    const p = await evaluate(`(() => { const el = document.querySelector('.home-solver [data-square="${name}"]'); el.scrollIntoView({block: "center"}); const r = el.getBoundingClientRect(); return {x: r.left + r.width / 2, y: r.top + r.height / 2}; })()`);
    for (const type of ["mousePressed", "mouseReleased"]) await command("Input.dispatchMouseEvent", { type, ...p, button: "left", clickCount: 1 });
  };
  const piece = name => evaluate(`!!document.querySelector('.home-solver [data-square="${name}"] svg')`);
  await waitFor(() => piece("h2"), "the puzzle has no position");
  // The move you made in the game is always wrong; another move may be as good as the engine's.
  assert.equal(puzzle.played, "g4", "the puzzle is not about 2.g4");
  const wrong = ["g2", "g4"];
  for (const sq of wrong) await square(sq);
  await waitFor(async () => (await state()) === "wrong", "a wrong move was not noticed");
  await waitFor(async () => (await piece(wrong[0])) && !(await piece(wrong[1])), "a wrong move was not taken back");
  for (const sq of [puzzle.best.slice(0, 2), puzzle.best.slice(2, 4)]) await square(sq);
  await waitFor(async () => (await state()) === "found", "the engine's move did not solve it");
  await waitFor(() => piece(puzzle.best.slice(2, 4)), "the solving move did not stay on the board");
  await screenshot("home-solved");
  await click('[data-home="close"]');
  await waitFor(async () => !(await has(".home-solver")), "the puzzle did not close");
  await reload();
  await waitFor(() => has('[data-home="last"]'), "Home did not come back");
  assert.equal(await evaluate('document.querySelectorAll("[data-home=solve]").length'), before - 1, "a solved puzzle came back");

  await waitFor(() => has('[data-home="study"]'), "the study is missing");
  assert.match(await text('[data-home="study"]'), /My endgames.*Chapter 1 of 1: Lucena/);
  await click('[data-home="study"] button');
  await view("study");
  await waitFor(() => evaluate('document.querySelector(".study-row.selected")?.textContent.includes("My endgames")'), "the study did not open");

  // An unfinished game comes back from Home.
  await openSetup();
  await opponent("person");
  await choose("play-time", "none");
  const match = await start();
  await playMove("e2", "e4");
  await waitFor(async () => (await status()) === "Black to move", "the game did not start");
  await home();
  await waitFor(() => has('[data-home="resume"]'), "the unfinished game is missing");
  for (const [width, height] of [[900, 600], [1280, 720], [1920, 1080]]) {
    await command("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
    await waitFor(() => evaluate(`innerWidth === ${width}`), "no resize");
    const spill = await evaluate(`(() => { const h = document.querySelector(".home"); return Math.max(h.scrollWidth - h.clientWidth, document.documentElement.scrollWidth - innerWidth); })()`);
    assert.ok(spill <= 1, `Home is ${spill}px too wide at ${width}x${height}`);
    await screenshot(`home-${width}`);
  }
  await click('[data-home="resume"]');
  await view("play");
  await waitFor(() => evaluate(`document.querySelector(".play-screen")?.dataset.matchId === ${JSON.stringify(match)}`), "the wrong game was resumed");
  console.log("RBC_HOME_YOU_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_HOME_YOU_FAIL");
  process.exitCode = 1;
});
