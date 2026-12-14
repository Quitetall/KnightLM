// RBCUI-LIB-08. A game edit from a page that has not seen a database switch made
// elsewhere is refused with a message, and changes neither file.
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ evaluate, click, clickText, view, open }) => {
  await view("home");
  const post = (path, body) => evaluate(`fetch(${JSON.stringify(path)}, {method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify(${JSON.stringify(body)})}).then(async r => ({status: r.status, body: await r.json()}))`);
  const seed = async white => {
    const reply = await post("/api/games", {pgn: `[White "${white}"]\n[Black "Fixture"]\n[Result "*"]\n\n1. d4 d5 2. c4 e6 *`});
    if (reply.status !== 201) throw new Error("could not seed " + white + ": " + JSON.stringify(reply));
    return reply.body.imported[0];
  };
  const game = id => evaluate(`fetch("/api/games/${id}").then(response => response.json())`);
  const original = await evaluate('fetch("/api/databases").then(r => r.json()).then(list => list.find(db => db.current)?.name)');
  if (!original) throw new Error("the open database is not listed");
  const id = await seed("Fence fixture");

  await open("workbench", "database");
  await click(".lib-search button");
  await waitFor(() => evaluate(`!!document.querySelector('[data-game-id="${id}"]')`), "fence fixture not listed");
  await click(`[data-game-id="${id}"]`);
  await view("analysis");
  await click('[data-analysis-view="detailed"]');
  await waitFor(() => evaluate(`!!document.querySelector('a[href="/api/games/${id}/pgn"]')`), "opened the wrong game");
  await waitFor(() => evaluate(`(() => {
    const entry = [...document.querySelectorAll(".tree .tnode")].find(button => button.textContent.trim().split(/\\s+/).includes("d5"));
    if (!entry) return false;
    entry.click();
    return true;
  })()`), "tree node missing: d5");

  // Another window opens another database, and stores a game there.
  const switched = await post("/api/databases", {name: "Fence other"});
  if (switched.status !== 200) throw new Error("could not open another database: " + JSON.stringify(switched));
  const other = await seed("Other file");
  const before = await game(other);

  await clickText(".detailed-analysis button", "Keep up to current move");
  await waitFor(() => evaluate('document.querySelector(".topbar .status")?.textContent.includes("Another database was opened in another window")'), "the refused edit did not say why");
  const after = await game(other);
  if (after.moves !== before.moves) throw new Error("the edit reached the other database's game");

  const back = await post("/api/databases/switch", {name: original});
  if (back.status !== 200) throw new Error("could not switch back: " + JSON.stringify(back));
  if ((await game(id)).moves !== "d4 d5 c4 e6") throw new Error("the refused edit changed the game");
  // With its own file open again, the same page edits its game.
  await clickText(".detailed-analysis button", "Keep up to current move");
  await waitFor(async () => (await game(id)).moves === "d4 d5", "the edit failed once its file was open again");
  console.log("RBC_DB_SWITCH_FENCE_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_DB_SWITCH_FENCE_FAIL");
  process.exitCode = 1;
});
