// The Library in the UI v2 layout: the first game is previewed (its last
// position and what to do with it), pointing at another game previews that one,
// Open in Analysis and Review work from the preview, importing and managing
// databases are folded away, the page fits three window sizes, and a new
// database drops the tabs' links to the old one's games but keeps their lines,
// drops the old one's lists (the Library's and Practice's) and Practice's pick
// before the new lists arrive, and Review's chooser then offers the new one's
// games.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, clickText, setField, view, open, screenshot }) => {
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
  await open("workbench", "database");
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
  await open("workbench", "database");
  await waitFor(async () => !!(await previewed()), "the preview did not come back");
  await click('.lib-preview [data-lib="review"]');
  await view("review");

  // Practice keeps its game list and the game picked from it across pages.
  await open("train", "practice");
  await clickText(".practice button", "Guess the move");
  await waitFor(() => evaluate(`!!document.querySelector('.practice-row select option[value="${ids[0]}"]')`), "Practice does not list the games");
  await setField(".practice-row select", String(ids[0]), "change");

  await open("workbench", "database");
  for (const [width, height] of [[900, 600], [1280, 720], [1920, 1080]]) {
    await command("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
    await new Promise(resolve => setTimeout(resolve, 300));
    const overflow = await evaluate("document.documentElement.scrollWidth - innerWidth");
    if (overflow > 0) throw new Error(`the page scrolls sideways at ${width}x${height}: ${overflow}px`);
    await screenshot(`library-${width}x${height}`);
  }

  // Game ids name other games in another file. The Library can be open over an
  // Analysis tab that stays active, and that tab's line must outlive the switch.
  const tabs = () => evaluate('JSON.parse(localStorage.getItem("rbc.session.v1") || "null")?.workspaces ?? []');
  const tabOf = async kind => (await tabs()).find(tab => tab.kind === kind);
  const analysis = await tabOf("analysis"), review = await tabOf("review");
  assert.ok(analysis?.pgn.includes("Qxf7") && review, "the Analysis and Review tabs are not saved: " + JSON.stringify(await tabs()));
  const activate = key => click(`[data-workspace-key="${key}"] .ws-name`);
  await activate(analysis.key);
  await view("analysis");
  await open("workbench", "database");
  // Hold the new file's list in the page: until it lands, a row of the old
  // file's list would open the game with that id in the new file.
  await evaluate(`(() => {
    const fetchOriginal = window.fetch.bind(window);
    window.heldLists = [];
    window.fetch = async (...args) => {
      const response = await fetchOriginal(...args);
      const path = new URL(args[0].url || args[0], location.href).pathname;
      const method = (args[0].method || args[1]?.method || "GET").toUpperCase();
      if (window.holdLists && method === "GET" && path === "/api/games") {
        await new Promise(resolve => window.heldLists.push(resolve));
      }
      return response;
    };
  })()`);
  await waitFor(() => evaluate('document.querySelectorAll(".library [data-game-id]").length >= 2'), "the old database's games are not listed");
  await evaluate("window.holdLists = true");
  await setField('input[placeholder="New database…"]', "Library v2 second");
  await clickText('.dbs:has(input[placeholder="New database…"]) button', "Create");
  await waitFor(async () => (await evaluate("window.heldLists.length")) > 0, "the new database's games were not asked for");
  await waitFor(() => evaluate('!document.querySelector(".library [data-game-id]") && !document.querySelector(".lib-preview")'), "the Library still offers the old database's games");
  const asked = await evaluate("window.heldLists.length");
  await open("train", "practice");
  await waitFor(async () => (await evaluate("window.heldLists.length")) > asked, "Practice did not ask for the new database's games");
  await waitFor(() => evaluate('[...document.querySelector(".practice-row select").options].map(option => option.value).join() === "0"'), "Practice still offers the old database's games");
  await clickText(".practice-row button", "Practise");
  await waitFor(() => evaluate('document.querySelector(".practice .engine-body .best")?.textContent === "choose a game first"'), "Practise opened the game picked in the old database");
  await evaluate("window.holdLists = false; window.heldLists.splice(0).forEach(release => release()); true");
  await waitFor(async () => (await tabs()).every(tab => tab.game_id === null), "a tab kept a game id of the old database");
  // The Review tab lost its game, so it offers the recent games: the new file's.
  const fresh = await evaluate(`fetch("/api/games", {method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify({pgn:'[White "Eve"]\\n[Black "Fay"]\\n[Result "0-1"]\\n\\n1. f3 e5 2. g4 Qh4# 0-1'})}).then(r => r.json()).then(j => j.imported[0])`);
  assert.ok(fresh, "could not add a game to the new database");
  await open("workbench", "analysis");
  await activate(review.key);
  await view("review");
  await waitFor(() => evaluate(`[...document.querySelectorAll(".review-choose [data-review-game]")].map(game => game.dataset.reviewGame).join() === "${fresh}"`), "Review does not offer the new database's games");
  await activate(analysis.key);
  await view("analysis");
  await waitFor(async () => (await tabOf("analysis"))?.pgn.includes("Qxf7"), "the Analysis tab lost its line in the database switch");
  console.log("RBC_LIBRARY_V2_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_LIBRARY_V2_FAIL");
  process.exitCode = 1;
});
