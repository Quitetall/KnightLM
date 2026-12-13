// The new-game board turns with the "You play" chip, at once, the way the
// player bars do.
const { withBrowser, waitFor } = require("./browser");
const { playHelpers } = require("./play");

withBrowser(async (ctx) => {
  const { evaluate, view } = ctx;
  const { openSetup, opponent, choose } = playHelpers(ctx);
  // The square drawn first is the far corner: a8 faces White, h1 faces Black.
  const corner = () => evaluate('document.querySelector(".play-board .board [data-square]")?.dataset.square');
  const bottomBar = () => evaluate('document.querySelector(".player-bar.bottom")?.dataset.color');
  const facing = async (side, corner_) => {
    await waitFor(async () => (await corner()) === corner_, `the setup board does not face ${side}`);
    await waitFor(async () => (await bottomBar()) === side, `the bottom player bar is not ${side}`);
  };
  await view("home");
  await openSetup();
  await opponent("engine");
  await choose("play-color", "white");
  await facing("white", "a8");
  await choose("play-color", "black");
  await facing("black", "h1");
  await choose("play-color", "white");
  await facing("white", "a8");
  // Against a person the chip says which way the board faces, and it turns too.
  await opponent("person");
  await choose("play-color", "black");
  await facing("black", "h1");
  console.log("RBC_PLAY_SETUP_ORIENTATION_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_PLAY_SETUP_ORIENTATION_FAIL");
  process.exitCode = 1;
});
