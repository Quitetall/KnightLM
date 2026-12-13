// Chess960 in Play: a game with a person or the engine can start from a
// Chess960 position; a game against a model cannot choose it.
const { withBrowser, waitFor } = require("./browser");
const { playHelpers } = require("./play");

withBrowser(async (ctx) => {
  const { evaluate, view } = ctx;
  const { text, game, openSetup, opponent, choose, start } = playHelpers(ctx);
  const startField = () => evaluate('document.querySelector(".play-start-position")?.closest(".field")?.hidden');
  await view("home");

  await openSetup();
  await opponent("ai");
  await waitFor(async () => (await startField()) === true, "a game against a model offers Chess960");

  await opponent("person");
  await waitFor(async () => (await startField()) === false, "a game between people does not offer Chess960");
  if (!/Models play standard chess only/.test(await text(".play-setup"))) throw new Error("the setup does not say models play standard chess");
  await choose("play-start-position", "chess960");
  const id = await start();
  const played = await game(id);
  if (played.ruleset !== "chess960-v1") throw new Error("the game was not created as Chess960: " + JSON.stringify(played));
  if (!played.pgn.includes('[Variant "Chess960"]') || !played.pgn.includes("[FEN ")) throw new Error("the PGN does not say where the game started: " + played.pgn);
  const back = played.fen.split("/")[7].split(" ")[0];
  if (!/^[RNBQK]{8}$/.test(back) || back.toLowerCase() !== played.fen.split("/")[0]) throw new Error("not a Chess960 start: " + played.fen);

  // The choice is remembered, and Standard brings the usual start back.
  await openSetup();
  await opponent("engine");
  await waitFor(() => evaluate('document.querySelector(\'.play-start-position [data-choice="chess960"]\')?.getAttribute("aria-pressed") === "true"'), "the Chess960 choice was not remembered");
  await choose("play-start-position", "standard");
  await opponent("person");
  const standard = await game(await start());
  if (standard.ruleset !== "standard-v1" || standard.fen !== "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1") {
    throw new Error("Standard did not start from the usual position: " + JSON.stringify(standard));
  }
  console.log("RBC_PLAY_CHESS960_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_PLAY_CHESS960_FAIL");
  process.exitCode = 1;
});
