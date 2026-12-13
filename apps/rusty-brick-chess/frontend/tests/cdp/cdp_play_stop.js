// Stop in Play: the model seat's provider takes the request and never answers;
// Stop shows while the game waits, ends the wait, and the game goes on with
// the model to move. It starts an app server of its own (RBC_BIN, serving
// RBC_STATIC), so the only game is its own.
const assert = require("node:assert/strict");
const { withBrowser, withServer, waitFor } = require("./browser");
const { withProvider } = require("./mock_provider");

function reply(say, { url }) {
  if (url.endsWith("/models")) return say.json(200, { data: [{ id: "fake-model" }] });
  // A stalled provider: the request is taken and never answered.
}

withProvider(0, reply, model => withServer({}, url => withBrowser(async ({ evaluate, click, destination, view }) => {
  const shown = selector => evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); return !!el && !el.hidden; })()`);
  await view("home");
  const game = await evaluate(`(async () => {
    const post = (path, body) => fetch(path, {method: "POST", headers: {"content-type": "application/json"}, body: JSON.stringify(body || {})}).then(r => r.json());
    const provider = await post("/api/providers", {label: "Stalled", base_url: "http://127.0.0.1:${model}/v1"});
    const match = await post("/api/ai/matches", {config: {start_fen: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
      white: {kind: "human", name: "You"}, black: {kind: "model", provider: "provider:" + provider.id, model: "fake-model"}, max_plies: 300, rated: false}});
    await post("/api/ai/matches/" + match.id + "/move", {mv: "e2e4"});
    return match.id;
  })()`);
  assert.ok(game, "the game was not created");

  await destination("play");
  await view("play");
  await waitFor(() => evaluate('!!document.querySelector(".play-setup")'), "the setup panel did not open");
  await evaluate('document.querySelector(".play-recent").open = true');
  const card = `.match-card[data-match-id="${game}"]`;
  await waitFor(() => evaluate(`!!document.querySelector(${JSON.stringify(card)})`), "the game is not listed");
  await click(card);
  await waitFor(() => evaluate(`document.querySelector(".play-screen")?.dataset.matchId === ${JSON.stringify(game)}`), "the game did not open");
  assert.equal(await shown(".match-stop"), false, "Stop shows while nothing runs");

  // The game may ask for the model's move by itself when it opens on its turn.
  await waitFor(async () => await shown(".match-model-move") || await shown(".match-stop"), "the model's turn cannot be asked for");
  if (await shown(".match-model-move")) await click(".match-model-move");
  await waitFor(() => shown(".match-stop"), "Stop does not show while the model is asked");
  // The provider took the request and stalls; Stop ends the wait.
  await new Promise(resolve => setTimeout(resolve, 1000));
  await click(".match-stop");
  await waitFor(async () => !await shown(".match-stop") && await shown(".match-model-move"), "Stop did not end the wait");
  await waitFor(() => evaluate('document.querySelector(".play-game .match-error")?.textContent.trim().length > 0'), "the stopped move is not reported");
  assert.equal(await evaluate('document.querySelector(".play-game .match-error").textContent.trim()'),
    "Stopped before the model answered.", "the stop is reported as a failure");
  assert.equal(await evaluate('!!document.querySelector(".playai-use-bot")'), false, "a deliberate stop offers the test bot");
  const moves = await evaluate(`fetch("/api/ai/matches/${game}").then(r => r.json()).then(view => view.moves.length)`);
  assert.equal(moves, 1, "a stopped move changed the game");

  // A move asked for elsewhere (before this view was reopened) keeps the game
  // waiting; asking again says so and offers Stop for it.
  await evaluate(`(fetch("/api/ai/matches/${game}/model-move", {method: "POST", headers: {"content-type": "application/json"}, body: "{}"}).catch(() => {}), true)`);
  await new Promise(resolve => setTimeout(resolve, 1000));
  await click(".match-model-move");
  await waitFor(() => evaluate('document.querySelector(".play-game .match-error")?.textContent.includes("already waiting")'), "the waiting game is not reported");
  await waitFor(() => shown(".match-stop"), "Stop is not offered for the call already running");
  await click(".match-stop");
  await waitFor(async () => !await shown(".match-stop"), "Stop stayed after stopping the other call");
  console.log("PLAY_STOP_PASS");
}, { url, width: 1400, height: 900 }))).catch(error => {
  console.error(error);
  console.log("PLAY_STOP_FAIL");
  process.exitCode = 1;
});
