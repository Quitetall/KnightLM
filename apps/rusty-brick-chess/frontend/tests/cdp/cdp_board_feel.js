// The Analysis eval bar (White's point of view, either orientation) and the
// board resize grip (drag, keys, double-click, remembered on reload).
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ base, command, evaluate, click, view, screenshot }) => {
  await command("Page.navigate", { url: base + "?cold-launch" });
  await view("home");
  await click(".ws-plus");
  await view("newtab");
  await click('[data-newtab="analysis"]');
  await view("analysis");
  await waitFor(() => evaluate(`!!document.querySelector(".recorded-board .eval-bar")`), "Analysis board has no eval bar");

  // The engine answers from a fixture: +3.00 for the side to move.
  await evaluate(`(() => {
    const original = window.fetch.bind(window);
    window.fetch = async (...args) => {
      const request = args[0] instanceof Request ? args[0] : new Request(...args);
      if (new URL(request.url).pathname === "/api/analyze") {
        const line = {engine: "Fixture", version: "1", best_move: "e2e4", score_cp: 300, mate: null, depth: 12, pv: ["e2e4"], nodes: 1, nps: null};
        return new Response(JSON.stringify({game_over: null, engines: [{name: "Fixture", path: "", lines: [line], error: null}]}), {status: 200, headers: {"content-type": "application/json"}});
      }
      return original(...args);
    };
  })()`);
  const bar = () => evaluate(`(() => {
    const b = document.querySelector(".recorded-board .eval-bar");
    return b && {now: Number(b.getAttribute("aria-valuenow")), text: b.getAttribute("aria-valuetext"), cls: b.className};
  })()`);
  const analyze = () => evaluate(`[...document.querySelectorAll(".simple-analysis button")].find(b => !b.disabled)?.click()`);
  assert.match((await bar()).cls, /pending/, "the bar claims a score before any analysis");

  await analyze();
  await waitFor(async () => (await bar()).text === "+3.0", "White to move +3.00 did not show as +3.0");
  assert.ok((await bar()).now > 70, "White's share is not most of the bar: " + JSON.stringify(await bar()));
  await screenshot("eval-white");
  // The bar runs the board's height, and a standard board keeps no empty pocket rows.
  const fit = await evaluate(`(() => {
    const b = document.querySelector(".recorded-board .eval-bar").getBoundingClientRect();
    const r = document.querySelector(".recorded-board .board").getBoundingClientRect();
    return {top: Math.abs(b.top - r.top), bottom: Math.abs(b.bottom - r.bottom), pockets: [...document.querySelectorAll(".recorded-board .pockets")].filter(p => p.offsetHeight > 0).length};
  })()`);
  assert.ok(fit.top <= 2 && fit.bottom <= 2, "the eval bar does not line up with the board: " + JSON.stringify(fit));
  assert.equal(fit.pockets, 0, "a standard board shows empty pocket rows");

  // A new position drops the old score; +3.00 for Black to move is -3.0 for White.
  await evaluate(`document.body.dispatchEvent(new KeyboardEvent("keydown", {key: "/", bubbles: true, cancelable: true}))`);
  await waitFor(() => evaluate(`!!document.querySelector(".palette-input")`), "command bar did not open");
  await evaluate(`(() => { const i = document.querySelector(".palette-input"); i.value = "e4"; i.dispatchEvent(new Event("input", {bubbles: true})); })()`);
  await waitFor(() => evaluate(`/e4/.test(document.querySelector(".palette-item")?.textContent || "")`), "e4 not offered");
  await evaluate(`document.querySelector(".palette-input").dispatchEvent(new KeyboardEvent("keydown", {key: "Enter", bubbles: true, cancelable: true}))`);
  await waitFor(async () => /pending/.test((await bar()).cls), "the old score stayed on the bar after a move");
  await analyze();
  await waitFor(async () => (await bar()).text === "-3.0", "Black to move +3.00 did not show as -3.0");
  assert.ok((await bar()).now < 30, "Black's advantage still fills the bar");

  // Flipping the board puts White's share at the top.
  await evaluate(`document.querySelector(".recorded-board .board-wrap").focus()`);
  await evaluate(`document.querySelector(".recorded-board .board-wrap").dispatchEvent(new KeyboardEvent("keydown", {key: "f", bubbles: true, cancelable: true}))`);
  await waitFor(async () => /flipped/.test((await bar()).cls), "the bar did not follow the flipped board");

  // Resize grip: drag shrinks, the size survives a reload, keys step it, double-click resets.
  const width = () => evaluate(`Math.round(document.querySelector(".recorded-board .board-wrap").getBoundingClientRect().width)`);
  const stored = () => evaluate(`localStorage.getItem("rbc.board_px.analysis")`);
  const before = await width();
  const grip = await evaluate(`(() => { const r = document.querySelector(".recorded-board .board-resize").getBoundingClientRect(); return {x: r.left + r.width / 2, y: r.top + r.height / 2}; })()`);
  await command("Input.dispatchMouseEvent", { type: "mouseMoved", x: grip.x, y: grip.y });
  await command("Input.dispatchMouseEvent", { type: "mousePressed", x: grip.x, y: grip.y, button: "left", clickCount: 1 });
  await command("Input.dispatchMouseEvent", { type: "mouseMoved", x: grip.x - 60, y: grip.y - 150, button: "left", buttons: 1 });
  await command("Input.dispatchMouseEvent", { type: "mouseMoved", x: grip.x - 120, y: grip.y - 150, button: "left", buttons: 1 });
  await command("Input.dispatchMouseEvent", { type: "mouseReleased", x: grip.x - 120, y: grip.y - 150, button: "left", clickCount: 1 });
  await waitFor(async () => Math.abs((await width()) - (before - 120)) <= 3, `drag did not shrink the board by 120px (was ${before})`);
  const dragged = await width();
  assert.equal(Number(await stored()), dragged, "the dragged size was not remembered");
  await screenshot("resized");

  await command("Page.reload");
  await view("analysis");
  await waitFor(async () => Math.abs((await width()) - dragged) <= 3, "the size did not survive a reload");

  await evaluate(`document.querySelector(".recorded-board .board-resize").focus()`);
  await evaluate(`document.querySelector(".recorded-board .board-resize").dispatchEvent(new KeyboardEvent("keydown", {key: "ArrowUp", bubbles: true, cancelable: true}))`);
  await waitFor(async () => Math.abs((await width()) - (dragged + 24)) <= 3, "ArrowUp did not grow the board");
  // The resize key does not also step through the moves.
  await evaluate(`document.querySelector(".recorded-board .board-resize").dispatchEvent(new MouseEvent("dblclick", {bubbles: true}))`);
  await waitFor(async () => (await stored()) === null && Math.abs((await width()) - before) <= 3, "double-click did not reset the size");

  // Play's board has its own grip and size; small boards elsewhere have none.
  assert.equal(await evaluate(`document.querySelectorAll(".board-resize").length`), 1, "more than one grip on the Analysis page");
  console.log("RBC_BOARD_FEEL_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_BOARD_FEEL_FAIL");
  process.exitCode = 1;
});
