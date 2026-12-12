// The Play screen's game panel: watching, results, replay, the handoffs, and a
// game between two people.
const { withBrowser, waitFor } = require("./browser");
const { playHelpers } = require("./play");

withBrowser(async (ctx) => {
  const { evaluate, click, view } = ctx;
  const { text, status, current, game, openSetup, opponent, chooseAi, choose, start, move, openCard } = playHelpers(ctx);
  const plies = () => evaluate('document.querySelectorAll(".scoresheet .ply").length');
  await view("home");

  // Watch the configured model play itself, two steps through the UI.
  await openSetup();
  await chooseAi("default");
  await evaluate('document.querySelector(".play-ai-more").open = true');
  await click(".play-watch");
  await waitFor(async () => !!(await current()) && await evaluate('!!document.querySelector(".match-step")'), "watch game did not open");
  if (!(await text(".play-game h2"))?.includes(" vs ")) throw new Error("watch title does not name both seats");
  await click(".match-step");
  await waitFor(async () => await plies() === 1, "first step did not add a ply");
  await click(".match-step");
  await waitFor(async () => await plies() === 2, "second step did not add a ply");

  // A match that ends shows its result and why, and offers no more steps.
  const shortMatch = await evaluate(`(async()=>{
    const post = (p, b) => fetch(p, {method:'POST', headers:{'content-type':'application/json'}, body: JSON.stringify(b||{})}).then(r=>r.json());
    const m = await post('/api/ai/matches', {config:{start_fen:'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1',
      white:{kind:'model',provider:'mock',model:'w'}, black:{kind:'model',provider:'mock',model:'b'},
      max_plies:2, rated:false, watch:{white_reasoning:false, black_reasoning:false}}});
    const first = await post('/api/ai/matches/' + m.id + '/watch/step', {plies: 1});
    const stepped = await post('/api/ai/matches/' + m.id + '/watch/step', {plies: 1});
    return { id: m.id, fen: first.match?.fen, latestFen: stepped.match?.fen, result: stepped.match?.result };
  })()`);
  await openCard(shortMatch.id);
  await waitFor(async () => (await text(".result-head")) === "Draw" && (await text(".result-why"))?.includes("move limit"), "result or termination missing");
  if (await evaluate('!!document.querySelector(".match-step")')) throw new Error("a finished game still offers steps");

  // Export offers a file.
  await evaluate(`(()=>{
    window.__downloaded = null;
    window.__restoreClick = HTMLAnchorElement.prototype.click;
    HTMLAnchorElement.prototype.click = function () { window.__downloaded = this.download; };
  })()`);
  await click(".match-export");
  await waitFor(() => evaluate("window.__downloaded === 'game.pgn'"), "export did not offer game.pgn");
  await evaluate("HTMLAnchorElement.prototype.click = window.__restoreClick");

  // Review ply 1, then hand that position to Analysis. A decoy import made
  // during the handoff must not be the game that opens.
  await click('[data-match-ply="1"]');
  await waitFor(() => evaluate(`document.querySelector('[data-match-ply][aria-pressed="true"]')?.dataset.matchPly === "1"`), "ply 1 was not selected");
  if (!(await text(".replay-note"))?.includes("ply 1")) throw new Error("replay note missing");
  await evaluate(`(() => {
    const original = window.fetch.bind(window);
    window.fetch = async (request, init) => {
      const response = await original(request, init);
      const url = typeof request === "string" ? request : request.url;
      if (new URL(url, location.href).pathname === "/api/games" && (init?.method || request.method) === "POST") {
        window.__importedMatch = (await response.clone().json()).imported?.[0];
        const other = await original("/api/games", {
          method:"POST", headers:{"Content-Type":"application/json"},
          body:JSON.stringify({pgn:'[White "Decoy"]\\n[Black "Other import"]\\n[Result "*"]\\n\\n1. d4 *'}),
        });
        window.__otherGame = (await other.json()).imported?.[0];
      }
      return response;
    };
  })()`);
  await click(".match-open");
  await view("analysis");
  await waitFor(() => evaluate(`document.querySelector(".fen-line code")?.textContent === ${JSON.stringify(shortMatch.fen)}`), "reviewed position did not load in Analysis");
  const handoff = await evaluate(`({imported:window.__importedMatch, other:window.__otherGame, title:document.querySelector(".ws-tab.active .ws-name")?.textContent})`);
  if (!handoff.imported || !handoff.other || handoff.imported === handoff.other || /Decoy/.test(handoff.title || "")) throw new Error("handoff opened the wrong game: " + JSON.stringify(handoff));
  const before = await evaluate('document.querySelector(".analysis")?.dataset.analysisMode');
  await click('.analysis [data-analysis-view="detailed"]');
  await waitFor(() => evaluate('!!document.querySelector(".analysis .detailed-analysis:not([hidden]) .ann-editor")'), "detailed analysis did not open");
  await click('.analysis [data-analysis-view="simple"]');
  await waitFor(() => evaluate(`document.querySelector(".analysis")?.dataset.analysisMode === "simple" && document.querySelector(".fen-line code")?.textContent === ${JSON.stringify(shortMatch.fen)}`), "simple analysis lost the position");
  if (before !== "simple") throw new Error("Analysis did not open in simple mode");

  // Back on Play the same game is still on the board; save it to the library.
  await ctx.destination("play");
  await view("play");
  await waitFor(async () => (await current()) === shortMatch.id && await plies() === 2, "the game did not stay on the board");
  await click(".match-save");
  await waitFor(async () => (await text(".match-save")) === "Saved to library" && await evaluate('document.querySelector(".match-save").disabled'), "save did not report Saved to library");
  const gamesInDb = await evaluate(`fetch('/api/games?limit=5').then(r=>r.json()).then(v=>Array.isArray(v)?v.length:(v.games||[]).length)`);
  if (gamesInDb < 1) throw new Error("no game reached the library");

  // A rematch is a new game; pausing it reaches the status line.
  await click(".match-rematch");
  await waitFor(async () => { const id = await current(); return id && id !== shortMatch.id && await plies() === 0; }, "rematch did not open a fresh game");
  await click(".match-pause");
  await waitFor(async () => (await status())?.includes("paused"), "pause did not reach the status");

  // Two people at one board.
  await openSetup();
  await opponent("person");
  const friendId = await start();
  await move("e2", "e4");
  await waitFor(async () => (await status()) === "Black to move", "white's move did not land");
  await move("e7", "e5");
  await waitFor(async () => (await status()) === "White to move", "black's move did not land");
  const friendGame = await game(friendId);
  if (friendGame.white.kind !== "human" || friendGame.black.kind !== "human" || friendGame.moves.map(m => m.san).join(" ") !== "e4 e5") {
    throw new Error("person game was not recorded: " + JSON.stringify(friendGame.moves));
  }

  // Knights out and back twice: the position after 1. e4 e5 stands a third
  // time, and a draw can be claimed instead of agreed.
  const shuffle = [["g1", "f3"], ["g8", "f6"], ["f3", "g1"], ["f6", "g8"]];
  for (const [index, [from, to]] of [...shuffle, ...shuffle].entries()) {
    if (await evaluate('!!document.querySelector(".match-claim-draw")')) throw new Error("a draw was claimable before the third repetition");
    await move(from, to);
    await waitFor(async () => await plies() === 3 + index, `shuffle move ${from}${to} did not land`);
  }
  await waitFor(() => evaluate('!!document.querySelector(".match-claim-draw") && !document.querySelector(".match-draw")'), "the threefold repetition offered no claim");
  await click(".match-claim-draw");
  await waitFor(async () => (await text(".result-head")) === "Draw" && (await text(".result-why"))?.includes("threefold"), "the claimed draw did not end the game");
  if ((await game(friendId)).result?.termination !== "threefold repetition") throw new Error("the claim was not recorded");
  console.log("AI_MATCH_UI_PASS");
}).catch(error => {
  console.error(error);
  console.log("AI_MATCH_UI_FAIL");
  process.exitCode = 1;
});
