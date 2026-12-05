// RBCUI-PLAY-04. Read timed/live and completed games through their match cards.
const { withBrowser, waitFor } = require("./browser");
const { playHelpers } = require("./play");

withBrowser(async (ctx) => {
  const { evaluate, destination, view } = ctx;
  const { text, status, current, openSetup, openCard } = playHelpers(ctx);
  await view("home");
  const fixtures = await evaluate(`(async () => {
    const post = (route, body) => fetch(route,{method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify(body)})
      .then(async response => {
        if (!response.ok) throw new Error(route + " " + await response.text());
        return response.json();
      });
    const start_fen = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    const white = {kind:"model",provider:"mock",model:"TimedWhite"};
    const black = {kind:"human",name:"Timed Black"};
    const live = await post("/api/ai/matches",{config:{start_fen,white,black,max_plies:100,time_control:{initial_ms:180000,increment_ms:2000}}});
    await post("/api/ai/matches/" + live.id + "/model-move",{});
    const finished = await post("/api/ai/matches",{config:{
      start_fen,white:{kind:"model",provider:"mock",model:"DrawWhite"},
      black:{kind:"model",provider:"mock",model:"DrawBlack"},max_plies:1,
    }});
    await post("/api/ai/matches/" + finished.id + "/watch/step",{plies:1});
    const detail = id => fetch("/api/ai/matches/" + id).then(response=>response.json());
    return {live:await detail(live.id),finished:await detail(finished.id)};
  })()`);
  await openSetup();
  await evaluate('document.querySelector(".play-recent").open = true');
  const card = id => `.match-card[data-match-id="${id}"]`;
  await waitFor(async () => (await text(card(fixtures.live.id)))?.includes("live") && (await text(card(fixtures.finished.id)))?.includes("ended"), "live or ended match list state missing");
  if (!(await text(card(fixtures.live.id))).includes("TimedWhite vs Timed Black")) throw new Error("live card seats missing");
  if (!(await text(card(fixtures.finished.id))).includes("DrawWhite vs DrawBlack")) throw new Error("ended card seats missing");

  await openCard(fixtures.live.id);
  // The person plays Black, so the board faces Black and the model sits on top.
  const clock = ms => { const s = Math.floor(ms / 1000); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`; };
  await waitFor(async () => (await status()) === "Your move"
    && (await text('[data-clock="white"]')) === clock(fixtures.live.clock.white_ms), "live clock or turn did not match payload");
  if (await text(".player-bar.top .player-name") !== "TimedWhite" || await text(".player-bar.bottom .player-name") !== "Timed Black") throw new Error("seat names missing");
  if (!await evaluate('document.querySelector(".player-bar.bottom [data-clock=black]")?.classList.contains("run")')) throw new Error("the clock to move is not running");
  if (await evaluate('document.querySelector(".play-board .board [data-square]")?.dataset.square') !== "h1") throw new Error("Black perspective missing");
  if (!(await text(".scoresheet"))?.includes(fixtures.live.moves[0].san)) throw new Error("live SAN missing");

  await openCard(fixtures.finished.id);
  await waitFor(async () => (await text(".result-head")) === "Draw" && (await text(".result-why"))?.includes("move limit"), "draw result or termination not shown");
  if (await evaluate('!!document.querySelector(".match-step")')) throw new Error("a finished game still offers watch steps");

  await openCard(fixtures.live.id);
  // Leaving Play and coming back keeps the same game on the board.
  await destination("home");
  await view("home");
  await destination("play");
  await view("play");
  await waitFor(async () => (await current()) === fixtures.live.id && (await text(".scoresheet"))?.includes(fixtures.live.moves[0].san), "return to Play did not reopen the same match");
  console.log("RBC_PLAY_MATCH_LIST_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_PLAY_MATCH_LIST_FAIL");
  process.exitCode = 1;
});
