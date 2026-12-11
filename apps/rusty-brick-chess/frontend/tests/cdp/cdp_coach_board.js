// A coach turn through the real app: a scripted OpenAI-compatible model answers
// with a legal move, two marks and a pointer at an earlier ply, and the board
// draws them. It starts an app server of its own (RBC_BIN, serving RBC_STATIC),
// so the chat toggle starts from its default and the only game is its own.
const assert = require("node:assert/strict");
const { withBrowser, withServer, waitFor } = require("./browser");
const { withProvider } = require("./mock_provider");

const COACH = [
  "Provisional: e7e5",
  '<tool_call>{"name":"mark_arrow","arguments":{"from":"e7","to":"e5","color":"red"}}</tool_call>',
  '<tool_call>{"name":"mark_square","arguments":{"square":"e4","color":"blue"}}</tool_call>',
  '<tool_call>{"name":"show_game_move","arguments":{"ply":1}}</tool_call>',
  "I mirror the centre pawn.",
].join("\n");

function reply(say, { url, payload }) {
  if (url.endsWith("/models")) return say.json(200, { data: [{ id: "fake-model" }] });
  if (payload.stream !== true) {
    return say.json(200, {
      id: "c", object: "chat.completion", model: "fake-model",
      choices: [{ index: 0, message: { role: "assistant", content: COACH }, finish_reason: "stop" }],
      usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 },
    });
  }
  say.delta({ role: "assistant", content: COACH });
  say.end("stop");
}

withProvider(0, reply, model => withServer({}, url => withBrowser(async ({ evaluate, click, destination, view }) => {
  const texts = selector => evaluate(`[...document.querySelectorAll(${JSON.stringify(selector)})].map(item => item.textContent.trim())`);
  await view("home");
  // A provider for the scripted model, and a game waiting for its reply.
  const game = await evaluate(`(async () => {
    const post = (path, body) => fetch(path, {method: "POST", headers: {"content-type": "application/json"}, body: JSON.stringify(body || {})}).then(r => r.json());
    const provider = await post("/api/providers", {label: "Fake", base_url: "http://127.0.0.1:${model}/v1"});
    const match = await post("/api/ai/matches", {config: {start_fen: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
      white: {kind: "human", name: "You"}, black: {kind: "model", provider: "provider:" + provider.id, model: "fake-model"}, max_plies: 300, rated: false}});
    await post("/api/ai/matches/" + match.id + "/move", {mv: "e2e4"});
    return match.id;
  })()`);
  assert.ok(game, "the game was not created");

  const openGame = async () => {
    const card = `.match-card[data-match-id="${game}"]`;
    await waitFor(() => evaluate(`!!document.querySelector(${JSON.stringify(card)})`), "the game is not listed");
    await click(card);
    await waitFor(() => evaluate(`document.querySelector(".play-screen")?.dataset.matchId === ${JSON.stringify(game)}`), "the game did not open");
  };
  await destination("play");
  await view("play");
  // The chat toggle is part of the AI opponent's setup, and on by default.
  await waitFor(() => evaluate('!!document.querySelector(\'[data-opponent="ai"]\')'), "the setup panel did not open");
  await click('[data-opponent="ai"]');
  await waitFor(() => evaluate('!!document.querySelector(".play-chat-toggle")'), "the chat toggle is missing");
  assert.ok(await evaluate('document.querySelector(".play-chat-toggle").checked'), "chat is not on by default");
  await openGame();
  await waitFor(() => evaluate('!!document.querySelector(".match-model-move:not([hidden])")'), "the model's turn cannot be asked for");
  await click(".match-model-move");
  await waitFor(async () => (await texts(".chat-line.assistant")).some(line => /mirror the centre/.test(line)), "the coach's reply did not show");
  await waitFor(() => evaluate('document.querySelectorAll(".match-moves .ply").length === 2'), "the model's move is not in the moves");
  await waitFor(() => evaluate('document.querySelectorAll("svg.shapes line").length >= 1'), "the coach's arrow is not drawn");
  await waitFor(async () => {
    const pointed = await texts(".match-moves .ply.pointed");
    return pointed.length === 1 && /e4/.test(pointed[0]);
  }, "the coach did not point at 1. e4");
  await waitFor(() => evaluate('!!document.querySelector(".coach-pointer")'), "the pointed position is not shown");
  assert.equal((await texts(".chat-line.assistant")).length, 1, "the coach replied more than once");

  // Chat off, chosen in the setup: the game shows its note instead, and the
  // choice is stored.
  await click(".play-leave");
  await waitFor(() => evaluate('!!document.querySelector(".play-chat-toggle")'), "the setup panel did not come back");
  await click(".play-chat-toggle");
  await waitFor(() => evaluate('fetch("/api/model-seats").then(r => r.json()).then(seats => seats.chat === false)'), "chat off was not stored");
  await openGame();
  await waitFor(() => evaluate('!document.querySelector(".chat-log") && !!document.querySelector(".match-chat .hint")'), "with chat off the game still shows a chat");
  console.log("COACH_BOARD_PASS");
}, { url, width: 1500, height: 1000 }))).catch(error => {
  console.error(error);
  console.log("COACH_BOARD_FAIL");
  process.exitCode = 1;
});
