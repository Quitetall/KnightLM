// Puzzles in the UI v2 layout, with a real Stockfish: the Train hub shows a card
// for each destination; with nothing reviewed, Puzzles opens on the library and the
// "From your games" tab says how to get some; after a review it opens on your own
// mistake, a hint marks the piece, the engine's move solves it, Home agrees it is
// solved, and the layout fits three window sizes.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, destination, view, screenshot }) => {
  const has = sel => evaluate(`!!document.querySelector(${JSON.stringify(sel)})`);
  const text = sel => evaluate(`document.querySelector(${JSON.stringify(sel)})?.textContent.trim() || ""`);
  const source = () => evaluate('document.querySelector(".puzzles-page")?.dataset.puzzleSource');
  const reload = async () => {
    await evaluate("window.beforeReload = true");
    await command("Page.reload");
    await waitFor(() => evaluate('!window.beforeReload && document.querySelector("main")?.dataset.view'), "no reload");
  };
  const puzzles = async () => {
    await destination("train");
    await view("train");
    await click('[data-open-view="puzzles"]');
    await view("puzzles");
  };

  await view("home");
  await destination("train");
  await view("train");
  const cards = await evaluate('[...document.querySelectorAll(".hub-cards .newtab-card")].map(c => c.dataset.openView + ":" + !!c.querySelector(".newtab-sub")?.textContent.trim()).join(" ")');
  assert.equal(cards, "puzzles:true openings:true study:true practice:true", "Train hub cards");
  await screenshot("train-hub");

  await click('[data-open-view="puzzles"]');
  await view("puzzles");
  await waitFor(async () => (await source()) === "library", "with nothing reviewed Puzzles should open on the library");
  await click('[data-puzzle-tab="mine"]');
  await waitFor(() => has('.an-pane[data-pane="mine"]:not([hidden]) .puzzle-empty'), "the empty state for your games is missing");
  assert.match(await text('.an-pane[data-pane="mine"] .puzzle-empty'), /Review a game/);

  // A reviewed loss gives a mistake (2.g4 in the Fool's mate).
  await evaluate(`(async () => {
    const post = (url, body) => fetch(url, {method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify(body)}).then(r => r.json());
    const id = (await post("/api/games", {pgn: '[White "You"]\\n[Black "Bob"]\\n[Result "0-1"]\\n\\n1. f3 e5 2. g4 Qh4# 0-1'})).imported[0];
    if (!(await fetch("/api/games/" + id + "/report?depth=8")).ok) throw new Error("no report");
  })()`);
  const you = await evaluate('fetch("/api/you").then(r => r.json())');
  const mistake = you.mistakes[0];
  assert.ok(mistake, "the review gave no mistake");
  await reload();
  await puzzles();
  await waitFor(async () => (await source()) === "mine", "Puzzles did not open on your own mistake");
  assert.match(await text('[data-puzzle-tab="mine"] .tab-count'), /^\d+$/);
  const state = () => evaluate('document.querySelector(".mine-now")?.dataset.state');
  await waitFor(async () => (await state()) === "waiting", "your puzzle did not load");
  assert.match(await text(".mine-now .puzzle-turn"), /White to move/);
  const board = '.puzzle-board:not([hidden])';
  const piece = name => evaluate(`!!document.querySelector('${board} [data-square="${name}"] svg')`);
  await waitFor(() => piece("h2"), "the puzzle has no position");

  await click('[data-mine="hint"]');
  await waitFor(() => has(`${board} .shapes circle`), "the hint marked nothing");
  await screenshot("puzzles-mine-hint");
  const square = async name => {
    const p = await evaluate(`(() => { const el = document.querySelector('${board} [data-square="${name}"]'); el.scrollIntoView({block: "center"}); const r = el.getBoundingClientRect(); return {x: r.left + r.width / 2, y: r.top + r.height / 2}; })()`);
    for (const type of ["mousePressed", "mouseReleased"]) await command("Input.dispatchMouseEvent", { type, ...p, button: "left", clickCount: 1 });
  };
  // The move you made in the game is always wrong (2.g4 allows mate).
  assert.equal(mistake.played, "g4", "the puzzle is not about 2.g4");
  const wrong = ["g2", "g4"];
  for (const sq of wrong) await square(sq);
  await waitFor(async () => (await state()) === "wrong", "a wrong move was not noticed");
  await waitFor(async () => (await piece(wrong[0])) && !(await piece(wrong[1])), "a wrong move was not taken back");
  for (const sq of [mistake.best.slice(0, 2), mistake.best.slice(2, 4)]) await square(sq);
  await waitFor(async () => (await state()) === "found", "the engine's move did not solve it");
  await screenshot("puzzles-mine-solved");
  await new Promise(resolve => setTimeout(resolve, 300));
  assert.equal(await source(), "mine", "solving the last puzzle moved you to the library");
  assert.ok(!await has('[data-mine="next"]'), "Next puzzle offered with none left");
  assert.match(await text(".puzzle-left"), /last one/);

  // Home shares the solved list.
  const solved = await evaluate('JSON.parse(localStorage.getItem("rbc.home.solved") || "[]")');
  assert.ok(solved.some(([g, ply]) => g === mistake.game_id && ply === mistake.ply), "the solve was not remembered");

  for (const [width, height] of [[900, 600], [1280, 720], [1920, 1080]]) {
    await command("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
    await new Promise(resolve => setTimeout(resolve, 300));
    const fit = await evaluate(`(() => {
      const b = document.querySelector("${board} .board").getBoundingClientRect();
      return { overflow: document.documentElement.scrollWidth - innerWidth, right: b.right, width: b.width };
    })()`);
    if (fit.overflow > 0 || fit.right > width || fit.width < 200) throw new Error(`layout at ${width}x${height}: ${JSON.stringify(fit)}`);
    await screenshot(`puzzles-${width}x${height}`);
  }
  console.log("RBC_PUZZLES_V2_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_PUZZLES_V2_FAIL");
  process.exitCode = 1;
});
