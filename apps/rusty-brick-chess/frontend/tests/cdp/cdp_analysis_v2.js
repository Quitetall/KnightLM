// The Analysis page in the UI v2 layout, with a real Stockfish: the detailed panel
// has Engine / Explorer / Notes / Tools tabs, pointing at an engine line draws its
// first moves on the board, an explorer move plays on the board, the coach takes a
// third column on wide screens (and stays an overlay on narrow ones), and no
// window size scrolls the page sideways.
const { withBrowser, waitFor } = require("./browser.js");

withBrowser(async ({ command, evaluate, click, clickText, destination, view, screenshot }) => {
  await view("home");
  const engine = process.env.STOCKFISH_PATH;
  if (!engine) throw new Error("Set STOCKFISH_PATH to a local UCI engine for this suite");
  const seed = pgn => evaluate(`(async () => {
    const response = await fetch("/api/games", {
      method:"POST", headers:{"content-type":"application/json"},
      body:JSON.stringify({pgn:${JSON.stringify(pgn)}}),
    });
    return (await response.json()).imported?.[0];
  })()`);
  const game = await seed('[White "Layout White"]\n[Black "Layout Black"]\n[Result "*"]\n\n1. e4 e5 2. Nf3 Nc6 3. Bb5 *');
  if (!game || !await seed('[White "Other"]\n[Black "Game"]\n[Result "1-0"]\n\n1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. Ba4 1-0')) {
    throw new Error("could not seed games");
  }
  const configured = await evaluate(`fetch("/api/settings", {
    method:"PUT", headers:{"content-type":"application/json"},
    body:JSON.stringify({engine_path:${JSON.stringify(engine)}, depth:8}),
  }).then(response => response.ok)`);
  if (!configured) throw new Error("could not configure the engine");
  await evaluate("location.reload(); true");
  await view("home");
  await destination("workbench");
  await click('[data-open-view="database"]');
  await view("database");
  await waitFor(() => evaluate(`!!document.querySelector('[data-game-id="${game}"]')`), "game not listed");
  await click(`[data-game-id="${game}"]`);
  await view("analysis");
  await click('[data-analysis-view="detailed"]');
  const boardFen = () => evaluate('document.querySelector(".recorded-board .fen-line code")?.textContent');
  for (let i = 0; i < 5; i++) await click('.recorded-board button[title="Next"]');
  await waitFor(async () => (await boardFen() || "").startsWith("r1bqkbnr/pppp1ppp/2n5/1B2p3"), "could not step to 3. Bb5");

  // Tabs: Engine is open, the others are present and hidden.
  const tabs = await evaluate('[...document.querySelectorAll(".an-tabs [role=tab]")].map(t => t.dataset.paneTab + ":" + t.getAttribute("aria-selected")).join(" ")');
  if (tabs !== "engine:true explorer:false notes:false tools:false") throw new Error("unexpected tabs: " + tabs);
  const shown = () => evaluate('[...new Set([...document.querySelectorAll(".an-pane:not([hidden])")].map(p => p.dataset.pane))].join(" ")');
  if (await shown() !== "engine") throw new Error("only the Engine pane should show, got " + await shown());

  // Pointing at an engine line draws its first moves as arrows.
  await clickText(".detailed-analysis button", "Lines");
  await waitFor(() => evaluate('document.querySelectorAll(".lines .preview-engine-line").length >= 1'), "engine lines missing");
  const arrows = () => evaluate('document.querySelectorAll(".recorded-board .shapes line").length');
  const before = await arrows();
  await evaluate('document.querySelector(".lines .preview-engine-line").dispatchEvent(new PointerEvent("pointerenter")); true');
  await waitFor(async () => await arrows() >= before + 2, "hovering a line drew no arrows");
  await screenshot("analysis-hover-line");
  await evaluate('document.querySelector(".lines .preview-engine-line").dispatchEvent(new PointerEvent("pointerleave")); true');
  await waitFor(async () => await arrows() === before, "arrows stayed after the pointer left");

  // Explorer: the other game's reply is listed, and clicking it plays it.
  await click('[data-pane-tab="explorer"]');
  if (await shown() !== "explorer") throw new Error("Explorer tab did not show its pane");
  await waitFor(() => evaluate('!!document.querySelector(\'.explorer-table [data-explorer-move="a7a6"]\')'), "explorer did not list a6");
  if (!await evaluate('!!document.querySelector(\'[data-explorer-move="a7a6"] .wdl .w\')')) throw new Error("result bar missing");
  await screenshot("analysis-explorer");
  const fenBefore = await boardFen();
  await click('[data-explorer-move="a7a6"] .explorer-move');
  await waitFor(async () => (await boardFen())?.startsWith("r1bqkbnr/1ppp1ppp/p1n5"), "explorer move did not play: " + fenBefore);

  // Notes and Tools hold the annotation editor and the classifier.
  await click('[data-pane-tab="notes"]');
  if (!await evaluate('!!document.querySelector(".an-pane[data-pane=notes]:not([hidden]) .ann-editor")')) throw new Error("Notes has no annotation editor");
  await click('[data-pane-tab="tools"]');
  if (await shown() !== "tools") throw new Error("Tools tab did not show its pane");
  await click('[data-pane-tab="engine"]');

  // The coach: a third column at 1400 px, an overlay below 1260 px.
  await clickText(".detailed-analysis button", "AI chat");
  await waitFor(() => evaluate('!!document.querySelector(".analysis > .engine-dock")'), "coach did not open");
  const dock = () => evaluate(`(() => {
    const d = document.querySelector(".engine-dock").getBoundingClientRect();
    const p = document.querySelector(".engine-pane").getBoundingClientRect();
    return { position: getComputedStyle(document.querySelector(".engine-dock")).position, beside: d.left >= p.right - 1 };
  })()`);
  const size = async (width, height) => {
    await command("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
    await new Promise(resolve => setTimeout(resolve, 300));
  };
  await size(1700, 950);
  const wide = await dock();
  if (wide.position !== "static" || !wide.beside) throw new Error("coach is not a third column at 1700px: " + JSON.stringify(wide));
  await screenshot("analysis-1700-coach");
  await size(1100, 800);
  if ((await dock()).position !== "fixed") throw new Error("coach should overlay below 1600px");
  await click(".dock-close");

  // No window size scrolls the page sideways, and the board fits the window.
  for (const [width, height] of [[900, 600], [1280, 720], [1920, 1080]]) {
    await size(width, height);
    const fit = await evaluate(`(() => {
      const b = document.querySelector(".recorded-board .board").getBoundingClientRect();
      return { overflow: document.documentElement.scrollWidth - innerWidth, right: b.right, width: b.width };
    })()`);
    if (fit.overflow > 0 || fit.right > width || fit.width < 200) throw new Error(`layout at ${width}x${height}: ${JSON.stringify(fit)}`);
    await screenshot(`analysis-${width}x${height}`);
  }
  console.log("RBC_ANALYSIS_V2_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_ANALYSIS_V2_FAIL");
  process.exitCode = 1;
});
