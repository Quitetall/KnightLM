// Save PGN on the Analysis board saves the line on the board when it is not a
// Library game, with its start position; with nothing to save it is disabled.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ evaluate, click, setField, view, open, clickSquare }) => {
  await view("home");
  await open("workbench", "analysis");
  await click('[data-analysis-view="detailed"]');
  const board = ".recorded-board";
  const fen = () => evaluate(`document.querySelector("${board} .fen-line code")?.textContent`);
  const save = ".detailed-analysis .save-line-pgn";
  await waitFor(() => evaluate(`!!document.querySelector("${save}")`), "no Save PGN button for an unsaved line");
  assert.equal(await evaluate(`document.querySelector("${save}").disabled`), true, "Save PGN is enabled with nothing to save");

  // model::download clicks an anchor to a Blob; keep its name and text instead.
  await evaluate(`(() => {
    window.savedFiles = [];
    HTMLAnchorElement.prototype.click = function () {
      const name = this.download;
      fetch(this.href).then(response => response.text()).then(text => window.savedFiles.push({name, text}));
    };
  })()`);
  const saved = async () => {
    const before = await evaluate("window.savedFiles.length");
    await click(save);
    await waitFor(() => evaluate(`window.savedFiles.length > ${before}`), "Save PGN downloaded nothing");
    return evaluate("window.savedFiles[window.savedFiles.length - 1]");
  };

  await clickSquare(`${board} .board`, "e2");
  await clickSquare(`${board} .board`, "e4");
  await waitFor(async () => (await fen())?.includes("/4P3/"), "e4 was not played");
  await waitFor(() => evaluate(`!document.querySelector("${save}").disabled`), "Save PGN stayed disabled after a move");
  const line = await saved();
  assert.match(line.name, /\.pgn$/);
  assert.match(line.text, /1\. e4 \*/, "the saved PGN lacks the line: " + line.text);
  assert.ok(!line.text.includes("[FEN "), "a standard start was saved with a FEN tag");

  const position = "4k3/8/8/8/8/8/4P3/4K3 b - - 0 12";
  await setField(board + " .load input", position);
  await click(board + " .load button");
  await waitFor(async () => (await fen()) === position, "the position did not load");
  await clickSquare(`${board} .board`, "e8");
  await clickSquare(`${board} .board`, "d7");
  await waitFor(async () => (await fen())?.startsWith("8/3k4/"), "Kd7 was not played");
  const fromPosition = await saved();
  assert.ok(fromPosition.text.includes(`[SetUp "1"]`) && fromPosition.text.includes(`[FEN "${position}"]`), "the start is missing: " + fromPosition.text);
  assert.match(fromPosition.text, /12\.\.\. Kd7/, "the moves are not numbered from the start: " + fromPosition.text);

  // A position loaded with no moves is a line too, and so is a second one.
  for (const bare of ["8/8/4k3/8/8/4K3/4P3/8 w - - 0 1", "8/8/8/3k4/8/3K4/3P4/8 b - - 0 7"]) {
    await setField(board + " .load input", bare);
    await click(board + " .load button");
    await waitFor(async () => (await fen()) === bare, "the bare position did not load");
    await waitFor(() => evaluate(`!document.querySelector("${save}").disabled`), "Save PGN is disabled for a loaded position");
    const loaded = await saved();
    assert.ok(loaded.text.includes(`[FEN "${bare}"]`), "the loaded position was not saved: " + loaded.text);
  }
  console.log("RBC_ANALYSIS_SAVE_PGN_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_ANALYSIS_SAVE_PGN_FAIL");
  process.exitCode = 1;
});
