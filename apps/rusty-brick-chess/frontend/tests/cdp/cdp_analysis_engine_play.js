// RBCUI-PLAY-06. Play a real engine from Analysis with both colors.
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, setField, view, clickSquare, watchFetch, fetched, hold, release }) => {
  await view("home");
  if (!process.env.STOCKFISH_PATH) throw new Error("STOCKFISH_PATH is required");
  if (!await evaluate('fetch("/api/settings",{method:"PUT",headers:{"content-type":"application/json"},body:JSON.stringify({depth:5})}).then(response=>response.ok)')) {
    throw new Error("engine depth fixture failed");
  }
  await command("Page.reload");
  await waitFor(() => evaluate('performance.getEntriesByType("navigation")[0]?.type === "reload" && document.querySelector("main")?.dataset.view === "home"'), "app did not reload");
  const newAnalysis = async () => {
    await setField(".ws-new", "analysis", "change");
    await view("analysis");
    await click('[data-analysis-view="detailed"]');
  };
  const board = ".recorded-board";
  const fen = () => evaluate(`document.querySelector("${board} .fen-line code")?.textContent`);
  const start = "8/8/8/8/8/2k5/5R2/7K w - - 0 1";
  const load = async () => {
    await setField(board + " .load input", start);
    await click(board + " .load button");
    await waitFor(async () => await fen() === start, "custom FEN did not load");
  };
  const toggle = async enabled => evaluate(`(() => {
    const label = [...document.querySelectorAll(".detailed-analysis label")].find(label => label.textContent.trim() === "Play vs engine");
    const check = label?.querySelector("input");
    if (!check) throw new Error("engine opponent checkbox missing");
    if (check.checked !== ${enabled}) check.click();
  })()`);
  const side = value => setField('.detailed-analysis select:has(option[value="black"]):has(option[value="white"])', value, "change");
  const square = name => clickSquare(board, name);
  await newAnalysis();
  await load();
  const analyze = "/api/analyze";
  await watchFetch(analyze);
  await hold(analyze);
  const calls = () => fetched(analyze);

  await side("white");
  await toggle(true);
  await square("f2");
  await square("f3");
  await waitFor(async () => (await calls())[0]?.held && await evaluate('document.querySelector(".detailed-analysis")?.textContent.toLowerCase().includes("thinking")'), "engine did not enter thinking state");
  const waiting = await fen();
  if (!waiting?.includes(" b ")) throw new Error("white move did not hand the turn to engine");
  await square("c3");
  await square("c4");
  if (await fen() !== waiting) throw new Error("human moved during the engine turn");
  const [{ request: whiteRequest }] = await calls();
  if (whiteRequest?.depth !== 5 || whiteRequest?.fen !== waiting) throw new Error("engine settings or requested position changed");
  await release(analyze);
  await waitFor(async () => (await fen())?.includes(" w ") && await fen() !== waiting, "black engine reply did not apply");
  await waitFor(async () => !!(await calls())[0].response?.engines?.[0]?.lines?.[0]?.best_move, "black engine returned no legal reply");

  await toggle(false);
  await load();
  await side("black");
  await toggle(true);
  await waitFor(async () => (await fen())?.includes(" b ") && await fen() !== start, "white engine did not open for a black player");
  if (await evaluate(`document.querySelector("${board} .board [data-square]")?.dataset.square`) !== "h1") throw new Error("black perspective missing");

  await toggle(false);
  await load();
  await hold(analyze);
  await toggle(true);
  await waitFor(async () => { const all = await calls(); return all.length === 3 && all[2].held; }, "delayed opener not captured");
  await newAnalysis();
  const other = await fen();
  await release(analyze);
  await evaluate("new Promise(resolve => setTimeout(resolve, 350))");
  if (await fen() !== other || !other?.includes(" w ")) throw new Error("late engine reply changed a different workspace");
  console.log("RBC_ANALYSIS_ENGINE_PLAY_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_ANALYSIS_ENGINE_PLAY_FAIL");
  process.exitCode = 1;
});
