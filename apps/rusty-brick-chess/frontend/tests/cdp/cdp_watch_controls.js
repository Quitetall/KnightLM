// RBCUI-PLAY-08. Both entry routes, watch controls, and annotated notation.
const { withBrowser, waitFor } = require("./browser");
const { playHelpers } = require("./play");

withBrowser(async (ctx) => {
  const { evaluate, click, clickText, destination, view } = ctx;
  const { status, current, game, openSetup, chooseAi } = playHelpers(ctx);
  // "Watch it play itself" sits in the AI model settings and seats the chosen model twice.
  const openWatch = async (previous) => {
    await openSetup();
    await chooseAi("default");
    await evaluate('document.querySelector(".play-ai-more").open = true');
    await click(".play-watch");
    await waitFor(async () => { const id = await current(); return id && id !== previous && await evaluate('!!document.querySelector(".match-step-5")'); }, "watch game did not open");
    return current();
  };
  await view("home");
  await destination("workbench");
  await click('[data-open-view="engines"]');
  await view("engines");
  await clickText(".destination-grid button", "Play");
  await view("play");
  const first = await openWatch();
  const count = () => evaluate('document.querySelectorAll(".scoresheet .ply").length');
  await click(".match-step");
  await waitFor(async () => await count() === 1, "single step did not add exactly one ply");
  await click(".match-step-5");
  await waitFor(async () => await count() === 6, "five-step did not add exactly five plies");
  await click(".match-pause");
  await waitFor(async () => (await status())?.includes("paused"), "pause did not reach the UI");
  await click(".match-step");
  await waitFor(() => evaluate('document.querySelector(".play-game .match-error")?.textContent.includes("paused")'), "paused step did not report refusal");
  if ((await game(first)).moves?.length !== 6) throw new Error("paused match advanced");
  await click(".match-resume");
  await waitFor(async () => !(await status())?.includes("paused"), "resume did not reach the UI");
  await click(".match-step");
  await waitFor(async () => await count() === 7, "resumed match did not advance");
  if (!(await game(first)).pgn.includes("controls the centre")) throw new Error("watched PGN did not keep engine commentary");
  await click(".match-reset");
  await waitFor(async () => await count() === 0, "reset did not return to the start");
  await destination("home");
  await view("home");
  const second = await openWatch(first);
  if (first === second) throw new Error("second route did not create a new watch match");
  console.log("RBC_WATCH_CONTROLS_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_WATCH_CONTROLS_FAIL");
  process.exitCode = 1;
});
