// RBCUI-PLAY-03. Drive the actual board and recover from a failed model reply.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { playHelpers } = require("./play");

withBrowser(async (ctx) => {
  const { base, evaluate, click } = ctx;
  const { text, status, current, openSetup, chooseAi, choose, start, move, openCard } = playHelpers(ctx);
  const api = (path, method = "GET", data) => fetch(new URL("/api/" + path, base), {
    method, headers: {"content-type":"application/json"}, body: JSON.stringify(data),
  });
  const json = async (...args) => {
    const response = await api(...args);
    assert.ok(response.ok, args[0] + " returned " + response.status);
    return response.json();
  };
  const moves = game => game.moves.map(move => move.san).join(" ");

  await ctx.view("home");
  await openSetup();
  await chooseAi("default");
  await choose("play-color", "white");
  const id = await start();
  await waitFor(async () => (await status()) === "Your move", "default model game did not open");
  const path = "ai/matches/" + id;
  const game = () => json(path);
  const initial = await game();
  if (await text(".player-bar.top .player-name") !== "Default model") throw new Error("the default model is not named plainly");
  await move("e2", "e5");
  assert.equal((await game()).pgn, initial.pgn, "illegal board input modified the game");

  // Fail at the actual server/provider boundary. Hold that response in the
  // browser until the thinking state and blocked board input are observed.
  const modelUrl = (await json("settings")).model_url;
  await json("settings", "PUT", {model_url: new URL("/no-provider-here", base).href});
  await evaluate(`(() => {
    const fetchOriginal = window.fetch.bind(window);
    window.fetch = async (...args) => {
      const response = await fetchOriginal(...args);
      if (new URL(args[0].url || args[0], location.href).pathname.endsWith("/model-move") && !response.ok) {
        await new Promise(resolve => { window.releaseFailure = resolve; });
      }
      return response;
    };
  })()`);
  await move("e2", "e4");
  await waitFor(async () => (await status())?.includes("thinking") && await evaluate("!!window.releaseFailure"), "thinking state did not appear");
  await move("e7", "e5");
  assert.equal(moves(await game()), "e4", "board accepted a move while model was busy");
  assert.equal((await api(path + "/move", "POST", {mv:"e2e4"})).status, 400, "duplicate server action was accepted");
  await evaluate("window.releaseFailure()");
  await waitFor(async () => !!(await text(".play-game .match-error")) && (await status()) === "Default model to move", "provider failure was not visible");
  await json("settings", "PUT", {model_url: modelUrl});
  await click(".match-model-move");
  await waitFor(async () => moves(await game()) === "e4 e5" && (await status()) === "Your move", "manual retry failed");
  assert.ok((await game()).pgn.includes("1. e4 e5 *"));

  await move("g1", "f3");
  await waitFor(async () => (await game()).moves.length === 4 && (await status()) === "Your move", "auto reply did not finish");
  assert.match(await text(".scoresheet"), /Nf3/);
  // On your turn against a machine, a takeback removes its reply and your move.
  await click(".match-takeback");
  await waitFor(async () => (await game()).moves.length === 2 && (await status()) === "Your move", "takeback did not return to your move");
  assert.ok((await game()).pgn.includes("1. e4 e5 *"));
  await click(".match-resign");
  await waitFor(async () => (await game()).result?.score === "0-1" && (await text(".result-head")) === "You lost"
    && (await text(".result-why"))?.includes("resignation"), "resignation did not finish the game");
  const ended = await game();
  assert.ok(ended.pgn.includes('[Result "0-1"]'));

  // A rematch is a new game with the colours swapped; the original stays as it was.
  await click(".match-rematch");
  await waitFor(async () => { const next = await current(); return next && next !== id && (await status()) === "Your move"; }, "rematch did not open a new game");
  const rematch = await json("ai/matches/" + await current());
  assert.equal(rematch.black.kind, "human", "rematch did not swap colours");
  assert.equal(rematch.moves.length, 1, "the model did not open the rematch as White");
  assert.equal((await game()).pgn, ended.pgn, "rematch altered original");
  await openCard(id);
  await waitFor(async () => (await text(".result-head")) === "You lost", "could not reopen the finished game");
  console.log("RBC_PLAY_RECOVERY_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_PLAY_RECOVERY_FAIL");
  process.exitCode = 1;
});
