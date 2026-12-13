// A competitive game against a model: chosen in the setup, no take back and no
// chat while it runs, and the model's reasoning shown once it is over. A casual
// game keeps both.
const { withBrowser, waitFor } = require("./browser");
const { playHelpers } = require("./play");

withBrowser(async (ctx) => {
  const { evaluate, click, view } = ctx;
  const { text, current, game, openSetup, chooseAi, choose, start, move } = playHelpers(ctx);
  const has = selector => evaluate(`!!document.querySelector(${JSON.stringify(selector)})`);
  const plies = () => evaluate('document.querySelectorAll(".scoresheet .ply").length');
  await view("home");

  // Casual: take back and chat are there.
  await openSetup();
  await chooseAi("bot");
  await choose("play-mode", "casual");
  await choose("play-color", "white");
  const casual = await start();
  await waitFor(() => has(".match-takeback"), "a casual game offers no take back");
  if (!await has(".match-chat")) throw new Error("a casual game offers no chat");
  if ((await game(casual)).competitive) throw new Error("a casual game was created as competitive");

  // Competitive: the chat toggle goes from the setup, the game is moves only.
  await openSetup();
  await chooseAi("bot");
  await choose("play-mode", "competitive");
  await waitFor(() => evaluate('document.querySelector(".play-chat-toggle")?.closest(".field")?.hidden === true'), "the chat toggle is still offered");
  if (!/after the game/.test(await text(".play-setup"))) throw new Error("the setup does not say when the reasoning is shown");
  await choose("play-color", "white");
  const id = await start();
  if (id === casual) throw new Error("no new game started");
  await move("e2", "e4");
  await waitFor(async () => await plies() === 2, "the model did not answer");
  if (!await has(".match-competitive")) throw new Error("the game does not say it is competitive");
  for (const absent of [".match-takeback", ".match-chat", ".ply-reasoning"]) {
    if (await has(absent)) throw new Error("a competitive game shows " + absent);
  }
  const running = await game(id);
  if (!running.competitive) throw new Error("the game was not created competitive: " + JSON.stringify(running));
  // MatchView has no `rated`; the stored config does.
  const row = await evaluate(`fetch("/api/ai/matches").then(r => r.json()).then(rows => rows.find(row => row.id === ${JSON.stringify(id)}))`);
  const config = row && JSON.parse(row.config_json);
  if (!config || config.rated !== false) throw new Error("a game against a model was stored rated: " + JSON.stringify(config));
  if (running.moves[1].comment) throw new Error("the model's reasoning reached the page during the game");
  const refused = await evaluate(`fetch("/api/ai/matches/${id}/takeback", {method: "POST"}).then(r => r.status)`);
  if (refused !== 400) throw new Error("the server took a move back in a competitive game: " + refused);

  // Over: the reasoning is there, under the moves.
  await click(".match-resign");
  await waitFor(async () => (await text(".result-head")) === "You lost", "resigning did not end the game");
  await waitFor(async () => (await text(".ply-reasoning"))?.includes("Test bot"), "the model's reasoning is not shown after the game");
  if (!await evaluate('document.querySelector(\'[data-match-ply="2"]\')?.classList.contains("noted")')) throw new Error("the model's move is not marked as having reasoning");
  if ((await current()) !== id) throw new Error("another game took the board");
  console.log("RBC_PLAY_COMPETITIVE_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_PLAY_COMPETITIVE_FAIL");
  process.exitCode = 1;
});
