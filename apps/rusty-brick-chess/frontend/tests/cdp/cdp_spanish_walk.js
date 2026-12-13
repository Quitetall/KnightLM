// With Spanish chosen, Home, Practice, Openings, Puzzles, Review and the
// shortcut sheet show their own words in Spanish: each page is checked for the
// Spanish text and for the English it replaced.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, setField, destination, view, open }) => {
  // The language is stored in the database, so English is put back at the end:
  // a run left in Spanish fails every later suite on the same database.
  const setLanguage = async code => {
    await destination("settings");
    await view("settings");
    const select = `[...document.querySelectorAll("select")].find(s => [...s.options].some(o => o.value === ${JSON.stringify(code)}))`;
    await waitFor(() => evaluate(`!!${select}`), "no language choice: " + code);
    await evaluate(`(() => { const select = ${select}; select.value = ${JSON.stringify(code)}; select.dispatchEvent(new Event("change", {bubbles: true})); })()`);
    await waitFor(() => evaluate(`fetch("/api/settings").then(r => r.json()).then(s => s.language === ${JSON.stringify(code)})`), "the language was not saved: " + code);
  };
  const text = selector => evaluate(`document.querySelector(${JSON.stringify(selector)})?.textContent || ""`);
  // Waits for the Spanish, then checks none of the English is left beside it.
  const reads = async (selector, spanish, english = []) => {
    try {
      await waitFor(async () => { const shown = await text(selector); return spanish.every(word => shown.includes(word)); }, "");
    } catch {
      throw new Error(`${selector} does not read ${JSON.stringify(spanish)}: ${JSON.stringify(await text(selector))}`);
    }
    // An English word counts only as a whole word: "Resultado" is not "Result".
    // Each text node is read on its own, so neighbouring cells do not run together.
    const shown = await evaluate(`(() => {
      const root = document.querySelector(${JSON.stringify(selector)});
      if (!root) return "";
      const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
      const parts = [];
      while (walker.nextNode()) parts.push(walker.currentNode.textContent);
      return parts.join(" | ");
    })()`);
    for (const word of english) {
      const whole = new RegExp(`(^|[^\\p{L}])${word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}([^\\p{L}]|$)`, "u");
      assert.ok(!whole.test(shown), `${selector} still shows ${JSON.stringify(word)}: ${JSON.stringify(shown)}`);
    }
  };
  const clickNth = (selector, index) => evaluate(`document.querySelectorAll(${JSON.stringify(selector)})[${index}].click()`);

  await view("home");
  const player = "Walk Player";
  const seeded = await evaluate(`(async () => {
    const pgn = '[White "${player}"]\\n[Black "Walk Rival"]\\n[Result "1-0"]\\n\\n1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0';
    const game = await fetch("/api/games", {method: "POST", headers: {"content-type": "application/json"}, body: JSON.stringify({pgn})}).then(r => r.json());
    const rep = await fetch("/api/repertoires", {method: "POST", headers: {"content-type": "application/json"},
      body: JSON.stringify({name: "Walk repertoire", color: "white"})}).then(r => r.json());
    const cards = await fetch("/api/repertoires/" + rep.id + "/import", {method: "POST", headers: {"content-type": "application/json"},
      body: JSON.stringify({pgn: '[Result "*"]\\n\\n1. e4 e5 2. Nf3 *'})});
    // Practice names the configured engines; only the name is shown, so the
    // path need not exist and the suite needs no Stockfish.
    const engines = await fetch("/api/settings", {method: "PUT", headers: {"content-type": "application/json"},
      body: JSON.stringify({engines: [{name: "Walk engine", path: "/rbc-walk-missing-engine", options: {}}]})});
    return {game: game.imported?.[0], rep: rep.id, cards: cards.ok, engines: engines.ok};
  })()`);
  assert.ok(seeded.game && seeded.rep && seeded.cards && seeded.engines, "fixtures not created: " + JSON.stringify(seeded));
  await command("Page.reload");
  await view("home");

  await setLanguage("es");
  try {
    // Home: the recent games' head and the player's record.
    await destination("home");
    await view("home");
    await reads(".home .table .row.head", ["Blancas", "Negras", "Resultado"], ["White", "Black", "Result"]);
    await evaluate('document.querySelector(".home details").open = true');
    const profileSelect = `.home details select:has(option[value="${player}"])`;
    await waitFor(() => evaluate(`!!document.querySelector(${JSON.stringify(profileSelect)})`), "the profile list lacks the fixture player");
    await reads(`${profileSelect} option[value="${player}"]`, ["1 partida"], ["games"]);
    await setField(profileSelect, player, "change");
    await reads(".profile-card", ["1G · 0T · 0P", "de puntuación · 1 partida", "con blancas", "sin terminar"], ["score", "as White", "unfinished"]);

    // Practice: Guess the move, Spar's colour choice, then the engine match.
    await open("train", "practice");
    await clickNth(".practice-modes button", 0);
    await waitFor(() => evaluate(`!!document.querySelector('.practice-row select option[value="${seeded.game}"]')`), "the fixture game is not offered");
    await reads(`.practice-row select option[value="${seeded.game}"]`, ["contra"], [" vs "]);
    await setField(".practice-row select", String(seeded.game), "change");
    await clickNth(".practice-row button", 0);
    await reads(".practice .engine-body", ["Jugada 1 / 7", "0 acertadas · 0 falladas"], ["Move ", "correct", "missed"]);
    await clickNth(".practice-modes button", 1);
    await reads(".practice-row select", ["Jugar con blancas", "Jugar con negras"], ["Play White", "Play Black"]);
    await clickNth(".practice-modes button", 2);
    await reads(".practice .engine-body .muted", ["0 jugadas"], ["moves"]);
    await reads(".practice-row", ["Blancas: Walk engine", "Negras: Walk engine"], ["White: ", "Black: "]);

    // Openings: the explorer's column heads, then the repertoire row, the
    // colour choice and a training card.
    await open("train", "openings");
    await clickNth(".opening-shell .panel-head .chip", 0);
    await reads(".opening-shell .table.open .row.head", ["Blancas", "Negras"], ["White", "Black"]);
    await clickNth(".opening-shell .panel-head .chip", 1);
    await reads(".rep-list", ["Blancas", "tarjetas", "pendientes"], ["cards", "due", "white"]);
    await reads('.opening-shell select:has(option[value="white"])', ["Blancas", "Negras"], ["White", "Black"]);
    await clickNth(".rep-row button", 0);
    await reads(".opening-shell .engine-pane .best", ["Juega la jugada de las blancas"], ["Play "]);
    await reads(".opening-shell .row-btns .muted", ["facilidad", "repasos", "fallos"], ["ease", "reviews", "lapses"]);

    // Puzzles: a library puzzle's rating line.
    await open("train", "puzzles");
    await click('[data-puzzle-tab="library"]');
    await clickNth('.an-pane[data-pane="library"] .puzzle-choose button', 0);
    await reads('.an-pane[data-pane="library"] .puzzle-now', ["puntuación Lichess"], ["Lichess rating"]);

    // Review: the page that picks a game.
    await open("workbench", "review");
    await reads(".review-choose h1", ["Revisar una partida"], ["Review a game"]);

    // The shortcut sheet names Ctrl for yellow arrows and where Ctrl+Tab works.
    await evaluate(`(document.activeElement || document.body).dispatchEvent(new KeyboardEvent("keydown", {key: "?", bubbles: true, cancelable: true}))`);
    await waitFor(() => evaluate('!!document.querySelector(".keys")'), "the shortcut sheet did not open");
    await reads(".keys", ["Ctrl amarillo", "solo en la aplicación de escritorio"], ["both yellow", "ambos amarillo"]);
    await evaluate(`document.querySelector(".keys").dispatchEvent(new KeyboardEvent("keydown", {key: "Escape", bubbles: true}))`);
  } finally {
    await setLanguage("en");
  }
  console.log("SPANISH_WALK_PASS");
}, { width: 1500, height: 1000 }).catch(error => {
  console.error(error);
  console.log("SPANISH_WALK_FAIL");
  process.exitCode = 1;
});
