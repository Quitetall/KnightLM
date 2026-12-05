// Shared steps for suites that drive the Play screen: open its setup, pick an
// opponent, start, and move on the board with real mouse events.
const { waitFor } = require("./browser");

function playHelpers({ command, evaluate, click, destination, view }) {
  const text = selector => evaluate(`document.querySelector(${JSON.stringify(selector)})?.textContent.trim()`);
  const status = () => text(".match-status");
  // The game on the board, or "" while the setup panel is shown.
  const current = () => evaluate('document.querySelector(".play-screen")?.dataset.matchId || ""');
  const game = id => evaluate(`fetch("/api/ai/matches/" + ${JSON.stringify(id)}).then(r => r.json())`);
  // Open Play afresh (so its game list is reloaded) and leave any game on the
  // board for the setup panel.
  const openSetup = async () => {
    await destination("home");
    await view("home");
    await destination("play");
    await view("play");
    await waitFor(() => evaluate('!!document.querySelector(".play-setup, .play-leave, .match-new")'), "Play panel missing");
    await evaluate('document.querySelector(".play-leave, .match-new")?.click()');
    await waitFor(() => evaluate('!!document.querySelector(".play-setup")'), "setup panel did not open");
  };
  const opponent = kind => click(`[data-opponent="${kind}"]`);
  const chooseAi = async key => {
    await opponent("ai");
    await waitFor(() => evaluate(`!!document.querySelector('.play-ai-model option[value="${key}"]')`), "AI choice missing: " + key);
    await evaluate(`(() => {
      const select = document.querySelector(".play-ai-model");
      select.value = ${JSON.stringify(key)};
      select.dispatchEvent(new Event("change", {bubbles:true}));
    })()`);
  };
  const choose = (group, value) => click(`.${group} [data-choice="${value}"]`);
  // Start and wait for a new game to be on the board.
  const start = async () => {
    const before = await current();
    await waitFor(() => evaluate('!document.querySelector(".play-start")?.disabled'), "Play stayed disabled");
    await click(".play-start");
    await waitFor(async () => { const id = await current(); return id && id !== before; }, "game did not start");
    return current();
  };
  const square = async name => {
    const point = await evaluate(`(() => {
      const r = document.querySelector('.play-board [data-square="${name}"]')?.getBoundingClientRect();
      return r && {x:r.left + r.width / 2, y:r.top + r.height / 2};
    })()`);
    if (!point) throw new Error("missing square: " + name);
    for (const type of ["mousePressed", "mouseReleased"]) {
      await command("Input.dispatchMouseEvent", {type, ...point, button:"left", clickCount:1});
    }
  };
  const move = async (from, to) => { await square(from); await square(to); };
  // The recent-games list is part of the setup panel.
  const openCard = async id => {
    await openSetup();
    await evaluate('document.querySelector(".play-recent").open = true');
    await waitFor(() => evaluate(`!!document.querySelector('.match-card[data-match-id="${id}"]')`), "match card missing: " + id);
    await click(`.match-card[data-match-id="${id}"]`);
    await waitFor(async () => (await current()) === id, "match did not open: " + id);
  };
  return { text, status, current, game, openSetup, opponent, chooseAi, choose, start, square, move, openCard };
}

module.exports = { playHelpers };
