// RBCUI-PLAY-08. Both entry routes, two different models, per-side reasoning,
// the watch controls and annotated notation.
const { withBrowser, waitFor } = require("./browser");
const { playHelpers } = require("./play");

withBrowser(async (ctx) => {
  const { evaluate, click, clickText, destination, view, open } = ctx;
  const { text, status, game, openSetup, chooseWatch, start } = playHelpers(ctx);
  // "Two models" seats a model on each side; each side's reasoning has its own toggle.
  const openWatch = async (white, black, { blackReasoning = true } = {}) => {
    await openSetup();
    await chooseWatch(white, black);
    if (await evaluate('document.querySelector(".play-reasoning-black").checked') !== blackReasoning) {
      await click(".play-reasoning-black");
    }
    if (!await evaluate('document.querySelector(".play-reasoning-white").checked')) await click(".play-reasoning-white");
    if (!/watch/i.test(await text(".play-start"))) throw new Error("the start button does not say Watch");
    const id = await start();
    await waitFor(() => evaluate('!!document.querySelector(".match-step-5")'), "watch game did not open");
    return id;
  };
  const reasoning = () => text(".ply-reasoning");
  const count = () => evaluate('document.querySelectorAll(".scoresheet .ply").length');
  await view("home");
  await destination("play");
  await view("play");
  const first = await openWatch("bot", "default");
  const title = await text(".play-game h2");
  if (!title.includes("Test bot") || !title.includes("Default model")) throw new Error("watch title does not name both models: " + title);
  const watched = await game(first);
  if (watched.white.provider === watched.black.provider) throw new Error("both sides got the same model");
  await click(".match-step");
  await waitFor(async () => await count() === 1, "single step did not add exactly one ply");
  await waitFor(async () => (await reasoning())?.includes("Test bot"), "White's reasoning is not readable in the panel");
  await click(".match-step-5");
  await waitFor(async () => await count() === 6, "five-step did not add exactly five plies");
  await click(".match-pause");
  await waitFor(async () => /paused/i.test(await status()), "pause did not reach the UI");
  await click(".match-step");
  await waitFor(() => evaluate('document.querySelector(".play-game .match-error")?.textContent.includes("paused")'), "paused step did not report refusal");
  if ((await game(first)).moves?.length !== 6) throw new Error("paused match advanced");
  await click(".match-resume");
  await waitFor(async () => !/paused/i.test(await status()), "resume did not reach the UI");
  await click(".match-step");
  await waitFor(async () => await count() === 7, "resumed match did not advance");
  if (!(await game(first)).pgn.includes("controls the centre")) throw new Error("watched PGN did not keep engine commentary");
  // A ply picked in the scoresheet shows its own reasoning: Black's, from the configured model.
  await click('[data-match-ply="2"]');
  await waitFor(async () => (await reasoning())?.includes("controls the centre"), "Black's reasoning for ply 2 is not shown");
  if (!await evaluate('document.querySelector(\'[data-match-ply="2"]\').classList.contains("noted")')) throw new Error("a ply with reasoning is not marked");
  await click(".match-reset");
  await waitFor(async () => await count() === 0, "reset did not return to the start");

  // The other route in, with Black's reasoning off: only White's plies are annotated.
  await destination("home");
  await view("home");
  const second = await openWatch("default", "default", { blackReasoning: false });
  if (first === second) throw new Error("second route did not create a new watch match");
  await click(".match-step");
  await waitFor(async () => await count() === 1, "first ply missing");
  await click(".match-step");
  await waitFor(async () => await count() === 2, "second ply missing");
  const moves = (await game(second)).moves;
  if (!moves[0].comment?.includes("controls the centre") || moves[1].comment) {
    throw new Error("the reasoning toggles were not kept per side: " + JSON.stringify(moves));
  }

  // Play's White and Black models are stored on the server. Settings' default
  // model is the seat local/assistant, so it follows the person to another browser.
  const assistant = seat => seat?.provider === "local" && seat?.model === "assistant";
  const seats = await evaluate('fetch("/api/model-seats").then(r => r.json())');
  if (!assistant(seats.white) || !assistant(seats.black)) throw new Error("the default model was not stored as local/assistant: " + JSON.stringify(seats));
  // Stored seats win over what this browser remembers ("default" on both sides) ...
  const put = body => evaluate(`fetch("/api/model-seats", {method: "PUT", headers: {"content-type": "application/json"},
    body: ${JSON.stringify(JSON.stringify(body))}}).then(r => r.status)`);
  const bot = { provider: "local:rbc-test-bot", model: "rbc-test-bot" };
  if (await put({ white: bot, black: bot }) !== 200) throw new Error("the seats were not stored");
  const shown = () => evaluate('[document.querySelector(".play-watch-white")?.value, document.querySelector(".play-watch-black")?.value].join(",")');
  await openSetup();
  await click('[data-opponent="watch"]');
  await waitFor(async () => (await shown()) === "bot,bot", "the stored seats did not win over this browser's choice");
  // ... and a pick here is stored for the next browser.
  await chooseWatch("default", "bot");
  await waitFor(async () => {
    const now = await evaluate('fetch("/api/model-seats").then(r => r.json())');
    return assistant(now.white) && now.black?.provider === "local:rbc-test-bot";
  }, "the picks were not stored as seats");
  // With the seats empty, this browser's memory stands in.
  if (await put({}) !== 200) throw new Error("the seats were not cleared");
  await openSetup();
  await click('[data-opponent="watch"]');
  await waitFor(async () => (await shown()) === "default,bot", "empty seats did not fall back to this browser's choice");
  // A seat the server refuses to store is said on the card that picked it.
  await evaluate(`(() => {
    const original = window.fetch.bind(window);
    window.refuseSeats = true;
    window.fetch = async (...args) => {
      const path = new URL(args[0] instanceof Request ? args[0].url : String(args[0]), location.href).pathname;
      const method = (args[1]?.method || (args[0] instanceof Request ? args[0].method : "GET")).toUpperCase();
      if (window.refuseSeats && method === "PUT" && path === "/api/model-seats") {
        return new Response("seat refused by test", {status: 400});
      }
      return original(...args);
    };
  })()`);
  const seatError = () => text(".play-setup .play-seat-error");
  await chooseWatch("bot", "bot");
  await waitFor(async () => (await seatError())?.includes("seat refused by test"), "a refused seat save was not shown on the Two models card");
  await evaluate("window.refuseSeats = false");
  await chooseWatch("default", "bot");
  await waitFor(async () => (await seatError()) === "", "the seat error stayed after a save went through");
  console.log("RBC_WATCH_CONTROLS_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_WATCH_CONTROLS_FAIL");
  process.exitCode = 1;
});
