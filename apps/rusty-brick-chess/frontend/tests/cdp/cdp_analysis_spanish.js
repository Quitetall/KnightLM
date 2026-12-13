// In Spanish, the Analysis board's screen-reader names and the Library's sort
// words read in Spanish; switching back restores the English ones.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ evaluate, click, setField, destination, view, open }) => {
  const language = async code => {
    await destination("settings");
    await view("settings");
    await setField('.settings-form select:has(option[value="es"])', code, "change");
    await waitFor(() => evaluate(`fetch("/api/settings").then(response => response.json()).then(data => data.language === "${code}")`), code + " did not persist");
  };
  const board = ".recorded-board .board";
  const label = selector => evaluate(`document.querySelector(${JSON.stringify(selector)})?.getAttribute("aria-label")`);
  const newest = () => evaluate('document.querySelector(\'select option[value="newest"]\')?.textContent.trim()');

  await view("home");
  await language("es");
  await open("workbench", "analysis");
  await click('[data-analysis-view="detailed"]');
  await waitFor(async () => (await label(board)) === "Tablero de ajedrez", "the board is not named in Spanish");
  assert.equal(await label(`${board} [data-square="e2"]`), "e2, peón blanco");
  assert.equal(await label(`${board} [data-square="e4"]`), "e4, vacía");
  await open("workbench", "database");
  await waitFor(async () => (await newest()) === "Más recientes", "the Library sort is not in Spanish");

  await language("en");
  await open("workbench", "analysis");
  await click('[data-analysis-view="detailed"]');
  await waitFor(async () => (await label(board)) === "Chess board", "English did not come back");
  assert.equal(await label(`${board} [data-square="e2"]`), "e2, white pawn");
  console.log("RBC_ANALYSIS_SPANISH_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_ANALYSIS_SPANISH_FAIL");
  process.exitCode = 1;
});
