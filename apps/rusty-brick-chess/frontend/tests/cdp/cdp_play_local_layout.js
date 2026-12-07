// RBCUI-NEW-01 and NEW-03. Exercise distinct destinations and both human seats.
const { withBrowser, waitFor } = require("./browser");
const { playHelpers } = require("./play");

withBrowser(async (ctx) => {
  const { command, evaluate, click, destination, setField, view, screenshot } = ctx;
  const { text, status, current, game, openSetup, opponent, chooseAi, choose, start, move, openCard } = playHelpers(ctx);
  const open = async name => { await destination(name); await view(name); };
  const choices = () => evaluate('[...document.querySelectorAll(".destination-hub [data-open-view]")].map(button => button.dataset.openView).join(",")');
  await view("home");
  if (!await evaluate('!!document.querySelector(".home") && !document.querySelector(".play")')) throw new Error("launch did not show the Home menu");
  await open("train");
  if (await choices() !== "puzzles,openings,study,practice") throw new Error("Train choices missing");
  await screenshot("train-desktop");
  await open("workbench");
  if (await choices() !== "review,analysis,database,engines,tournaments,assistant,compare,stats") throw new Error("Workbench tools missing");
  await screenshot("workbench-desktop");

  // Play offers three opponents, and a person game is two people at one board.
  await openSetup();
  for (const kind of ["person", "engine", "ai"]) {
    if (!await evaluate(`!!document.querySelector('[data-opponent="${kind}"]')`)) throw new Error("opponent missing: " + kind);
  }
  await opponent("person");
  await choose("play-time", "none");
  const matchId = await start();
  await waitFor(async () => (await status()) === "White to move", "local game did not start");
  await move("e2", "e4");
  await waitFor(async () => (await status()) === "Black to move", "local move did not advance: e2e4");
  await move("e7", "e5");
  await waitFor(async () => (await status()) === "White to move", "local move did not advance: e7e5");
  const match = await game(matchId);
  if (match.white.kind !== "human" || match.black.kind !== "human" ||
      match.moves.map(move => move.san).join(",") !== "e4,e5") throw new Error("server did not record both human moves");
  if (!await evaluate(`(() => {
    const board = document.querySelector(".play-board .board").getBoundingClientRect();
    const panel = document.querySelector(".play-panel").getBoundingClientRect();
    return board.width > panel.width && board.right <= panel.left && board.bottom <= innerHeight;
  })()`)) throw new Error("Play board did not have priority at desktop width");
  await screenshot("play-desktop");

  for (const [kind, expected] of [["analysis","analysis"],["database","database"],["openings","openings"],["puzzles","puzzles"]]) {
    await setField(".ws-new", kind, "change");
    await view(expected);
  }
  await command("Emulation.setDeviceMetricsOverride", {width:390,height:844,deviceScaleFactor:1,mobile:true});
  await waitFor(() => evaluate(`(() => {
    const strip = document.querySelector(".workspaces");
    return innerWidth === 390 && strip.getBoundingClientRect().right <= innerWidth &&
      getComputedStyle(strip).overflowX === "auto" && strip.querySelectorAll(".ws-tab").length === 4;
  })()`), "workspace strip is clipped at narrow width");
  await evaluate('document.querySelector(".ws-tab .ws-name").scrollIntoView({block:"nearest",inline:"center"})');
  await click(".ws-tab .ws-name");
  await view("analysis");
  await open("play");
  await waitFor(async () => (await current()) === matchId && (await text(".scoresheet"))?.includes("e5"), "local game did not resume from Analysis");
  if (!await evaluate(`(() => {
    const board = document.querySelector(".play-board .board").getBoundingClientRect();
    const panel = document.querySelector(".play-panel").getBoundingClientRect();
    return board.top < panel.top && board.left >= 0 && board.right <= innerWidth;
  })()`)) throw new Error("narrow Play should fit the board above its controls");
  await screenshot("play-narrow");
  await command("Emulation.clearDeviceMetricsOverride");

  await openSetup();
  await chooseAi("default");
  await choose("play-color", "white");
  const modelGame = await start();
  await waitFor(async () => (await status()) === "Your move", "model game did not open separately");
  await openCard(matchId);
  await waitFor(async () => (await status()) === "White to move" &&
    (await text(".scoresheet"))?.includes("e5"), "local game did not resume independently of the model game");
  if (modelGame === matchId) throw new Error("the model game reused the local game");
  console.log("RBC_PLAY_LOCAL_LAYOUT_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_PLAY_LOCAL_LAYOUT_FAIL");
  process.exitCode = 1;
});
