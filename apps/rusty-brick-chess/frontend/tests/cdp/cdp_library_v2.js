// The Library in the UI v2 layout: the first game is previewed (its last
// position and what to do with it), pointing at another game previews that one,
// Open in Analysis and Review work from the preview, importing and managing
// databases are folded away, and the page fits three window sizes.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, destination, view, screenshot }) => {
  await view("home");
  const ids = await evaluate(`(async () => {
    const add = pgn => fetch("/api/games", {method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify({pgn})}).then(r => r.json()).then(j => j.imported[0]);
    return [
      await add('[Event "Club night"]\\n[White "Ann"]\\n[Black "Bob"]\\n[Result "1-0"]\\n\\n1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0'),
      await add('[White "Cal"]\\n[Black "Dee"]\\n[Result "1/2-1/2"]\\n\\n1. d4 d5 1/2-1/2'),
    ];
  })()`);
  await evaluate("location.reload(); true");
  await view("home");
  await destination("workbench");
  await click('[data-open-view="database"]');
  await view("database");
  const previewed = () => evaluate('document.querySelector(".lib-preview")?.dataset.previewId');
  await waitFor(() => evaluate('document.querySelectorAll("[data-game-id]").length >= 2'), "games not listed");
  await waitFor(async () => !!(await previewed()), "nothing is previewed");
  const shown = await previewed();
  assert.ok(ids.map(String).includes(shown), "the preview is not one of the games");
  assert.ok(!await evaluate('[...document.querySelectorAll("details.lib-tools")].some(d => d.open)'), "the tools should start folded");

  // Pointing at the other game previews it.
  const other = String(ids.find(id => String(id) !== shown));
  await evaluate(`document.querySelector('[data-game-id="${other}"]').dispatchEvent(new MouseEvent("mouseenter")); true`);
  await waitFor(async () => (await previewed()) === other, "pointing at a game did not preview it");
  // The mate game shows its final position: the queen on f7.
  await evaluate(`document.querySelector('[data-game-id="${ids[0]}"]').dispatchEvent(new MouseEvent("mouseenter")); true`);
  await waitFor(async () => (await previewed()) === String(ids[0]), "the first game is not previewed");
  await waitFor(() => evaluate('!!document.querySelector(\'.lib-preview [data-square="f7"] svg\') && !document.querySelector(\'.lib-preview [data-square="d1"] svg\')'), "the preview is not the final position");
  assert.match(await evaluate('document.querySelector(".lib-preview").textContent'), /Ann vs Bob.*Club night.*1-0, 4 moves/);
  await screenshot("library-preview");

  await click('.lib-preview [data-lib="analysis"]');
  await view("analysis");
  await destination("workbench");
  await click('[data-open-view="database"]');
  await view("database");
  await waitFor(async () => !!(await previewed()), "the preview did not come back");
  await click('.lib-preview [data-lib="review"]');
  await view("review");

  await destination("workbench");
  await click('[data-open-view="database"]');
  await view("database");
  for (const [width, height] of [[900, 600], [1280, 720], [1920, 1080]]) {
    await command("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
    await new Promise(resolve => setTimeout(resolve, 300));
    const overflow = await evaluate("document.documentElement.scrollWidth - innerWidth");
    if (overflow > 0) throw new Error(`the page scrolls sideways at ${width}x${height}: ${overflow}px`);
    await screenshot(`library-${width}x${height}`);
  }
  console.log("RBC_LIBRARY_V2_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_LIBRARY_V2_FAIL");
  process.exitCode = 1;
});
