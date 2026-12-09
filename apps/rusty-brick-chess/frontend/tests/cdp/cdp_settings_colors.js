// Highlight and arrow colours chosen in Settings: a colour is put on the page at
// once, kept over a reload, used by arrows on the board, and taken back by
// "Use the look's colour". Then the pages not covered elsewhere (Engines,
// Tournaments, Compare, Statistics, Assistant, Settings) are opened at three
// window sizes and must not scroll sideways.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, setField, destination, view, screenshot }) => {
  const prop = name => evaluate(`document.documentElement.style.getPropertyValue(${JSON.stringify(name)}).trim()`);
  const reload = async () => {
    await evaluate("window.beforeReload = true");
    await command("Page.reload");
    await waitFor(() => evaluate('!window.beforeReload && document.querySelector("main")?.dataset.view'), "no reload");
  };
  await view("home");
  await destination("settings");
  await view("settings");
  await waitFor(() => evaluate('document.querySelectorAll(".color-choice").length === 8'), "the colour pickers are missing");
  assert.equal(await prop("--arrow-red"), "", "a colour is set before you chose one");

  await setField('[data-color="--arrow-red"] input', "#123456");
  await waitFor(async () => (await prop("--arrow-red")) === "#123456", "the arrow colour was not applied");
  await setField('[data-color="--hl-last"] input', "#00ff00");
  await waitFor(async () => (await prop("--hl-last")).startsWith("color-mix("), "the highlight lost its transparency");
  await screenshot("settings-colors");

  await reload();
  assert.equal(await prop("--arrow-red"), "#123456", "the colour did not last a reload");

  // An arrow drawn with Shift uses it.
  await destination("workbench");
  await click('[data-open-view="analysis"]');
  await view("analysis");
  const sq = name => evaluate(`(() => { const r = document.querySelector('.recorded-board [data-square="${name}"]').getBoundingClientRect(); return {x: r.left + r.width / 2, y: r.top + r.height / 2}; })()`);
  const from = await sq("e2"), to = await sq("e4");
  await command("Input.dispatchMouseEvent", { type: "mousePressed", ...from, button: "right", buttons: 2, modifiers: 8, clickCount: 1 });
  await command("Input.dispatchMouseEvent", { type: "mouseMoved", ...to, button: "right", buttons: 2, modifiers: 8 });
  await command("Input.dispatchMouseEvent", { type: "mouseReleased", ...to, button: "right", buttons: 0, modifiers: 8, clickCount: 1 });
  await waitFor(() => evaluate('[...document.querySelectorAll(".recorded-board .shapes line")].some(l => getComputedStyle(l).stroke === "rgb(18, 52, 86)")'), "the Shift arrow is not in the chosen colour");

  await destination("settings");
  await view("settings");
  await click('[data-color="--arrow-red"] .link');
  await waitFor(async () => (await prop("--arrow-red")) === "", "reset did not take the colour back");
  assert.ok(!(await evaluate('localStorage.getItem("rbc.colors")')).includes("--arrow-red"), "reset kept the colour stored");

  const pages = [["workbench", "engines"], ["workbench", "tournaments"], ["workbench", "compare"], ["workbench", "stats"], ["workbench", "assistant"], [null, "settings"]];
  for (const [width, height] of [[900, 600], [1280, 720], [1920, 1080]]) {
    await command("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
    for (const [hub, page] of pages) {
      if (hub) {
        await destination(hub);
        await view(hub);
        await click(`[data-open-view="${page}"]`);
      } else {
        await destination(page);
      }
      await view(page);
      await new Promise(resolve => setTimeout(resolve, 200));
      const overflow = await evaluate("document.documentElement.scrollWidth - innerWidth");
      if (overflow > 0) throw new Error(`${page} scrolls sideways at ${width}x${height}: ${overflow}px`);
      if (width === 1280) await screenshot(`page-${page}`);
    }
  }
  console.log("RBC_SETTINGS_COLORS_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_SETTINGS_COLORS_FAIL");
  process.exitCode = 1;
});
