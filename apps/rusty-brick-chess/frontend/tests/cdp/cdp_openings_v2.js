// Openings in the UI v2 layout: the explorer has its own board. Clicking a move in
// the table plays it there and explores the new position; a move played on the
// board does the same; each row carries its result bar; the page fits three
// window sizes.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, destination, view, screenshot }) => {
  await view("home");
  const seeded = await evaluate(`(async () => {
    const add = pgn => fetch("/api/games", {method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify({pgn})}).then(r => r.json());
    await add('[White "A"]\\n[Black "B"]\\n[Result "1-0"]\\n\\n1. e4 e5 2. Nf3 Nc6 1-0');
    await add('[White "C"]\\n[Black "D"]\\n[Result "1/2-1/2"]\\n\\n1. e4 c5 2. Nf3 d6 1/2-1/2');
    await add('[White "E"]\\n[Black "F"]\\n[Result "0-1"]\\n\\n1. d4 d5 0-1');
    return true;
  })()`);
  assert.ok(seeded);
  await destination("train");
  await view("train");
  await click('[data-open-view="openings"]');
  await view("openings");
  const rows = () => evaluate('[...document.querySelectorAll(".opening .row:not(.head)")].map(r => r.dataset.explorerMove).join(" ")');
  const boardFen = () => evaluate('document.querySelector(".opening-board .fen-line code")?.textContent || ""');
  await waitFor(() => evaluate('!!document.querySelector(".opening-board:not([hidden]) .board")'), "the explorer has no board");
  await waitFor(async () => (await rows()) === "e2e4 d2d4", "the start position was not explored: " + await rows());
  const bar = await evaluate('getComputedStyle(document.querySelector(".opening .row:not(.head)")).backgroundImage');
  assert.match(bar, /linear-gradient/, "no result bar");
  await screenshot("openings-start");

  await click('[data-explorer-move="e2e4"] .explorer-move');
  await waitFor(async () => (await boardFen()).startsWith("rnbqkbnr/pppppppp/8/8/4P3/"), "clicking e4 did not play it");
  await waitFor(async () => (await rows()) === "e7e5 c7c5" || (await rows()) === "c7c5 e7e5", "the position after e4 was not explored: " + await rows());

  // A move on the board explores too.
  const square = async name => {
    const p = await evaluate(`(() => { const r = document.querySelector('.opening-board [data-square="${name}"]').getBoundingClientRect(); return {x: r.left + r.width / 2, y: r.top + r.height / 2}; })()`);
    for (const type of ["mousePressed", "mouseReleased"]) await command("Input.dispatchMouseEvent", { type, ...p, button: "left", clickCount: 1 });
  };
  await square("c7");
  await square("c5");
  await waitFor(async () => (await rows()) === "g1f3", "the position after 1...c5 was not explored: " + await rows());
  await screenshot("openings-sicilian");

  for (const [width, height] of [[900, 600], [1280, 720], [1920, 1080]]) {
    await command("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
    await new Promise(resolve => setTimeout(resolve, 300));
    const fit = await evaluate(`(() => {
      const b = document.querySelector(".opening-board .board").getBoundingClientRect();
      return { overflow: document.documentElement.scrollWidth - innerWidth, right: b.right, width: b.width };
    })()`);
    if (fit.overflow > 0 || fit.right > width || fit.width < 200) throw new Error(`layout at ${width}x${height}: ${JSON.stringify(fit)}`);
    await screenshot(`openings-${width}x${height}`);
  }
  console.log("RBC_OPENINGS_V2_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_OPENINGS_V2_FAIL");
  process.exitCode = 1;
});
