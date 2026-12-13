// Shared steps for suites that drive the Play screen: open its setup, pick an
// opponent, start, and move on the board with real mouse events.
const { waitFor } = require("./browser");

function playHelpers({ evaluate, click, clickSquare, destination, view }) {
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
  // Pick `key` in the model list `select`, once the list offers it.
  const pick = async (select, key) => {
    await waitFor(() => evaluate(`!!document.querySelector('${select} option[value="${key}"]')`), `model choice missing in ${select}: ${key}`);
    await evaluate(`(() => {
      const select = document.querySelector(${JSON.stringify(select)});
      select.value = ${JSON.stringify(key)};
      select.dispatchEvent(new Event("change", {bubbles:true}));
    })()`);
  };
  const chooseAi = async key => {
    await opponent("ai");
    await pick(".play-ai-model", key);
  };
  // "Two models": a model for each side.
  const chooseWatch = async (white, black) => {
    await opponent("watch");
    await pick(".play-watch-white", white);
    await pick(".play-watch-black", black);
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
  const move = async (from, to) => {
    await clickSquare(".play-board", from);
    await clickSquare(".play-board", to);
  };
  // The recent-games list is part of the setup panel.
  const openCard = async id => {
    await openSetup();
    await evaluate('document.querySelector(".play-recent").open = true');
    await waitFor(() => evaluate(`!!document.querySelector('.match-card[data-match-id="${id}"]')`), "match card missing: " + id);
    await click(`.match-card[data-match-id="${id}"]`);
    await waitFor(async () => (await current()) === id, "match did not open: " + id);
  };
  return { text, status, current, game, openSetup, opponent, chooseAi, chooseWatch, choose, start, move, openCard };
}

module.exports = { playHelpers };
