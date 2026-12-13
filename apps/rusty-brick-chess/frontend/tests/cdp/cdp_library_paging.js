// The Library lists 100 games at a time; "Show more games" adds the next page
// with the same filters, so game 101 opens without touching them.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ evaluate, click, clickText, setField, view, open }) => {
  await view("home");
  const ids = await evaluate(`(async () => {
    const games = [];
    for (let round = 0; round < 105; round++) {
      games.push('[White "Pager"]\\n[Black "Turner"]\\n[Round "' + round + '"]\\n[Result "*"]\\n\\n1. e4 *');
    }
    games.push('[White "Outsider"]\\n[Black "Turner"]\\n[Result "*"]\\n\\n1. d4 *');
    const response = await fetch("/api/games", {method:"POST", headers:{"content-type":"application/json"}, body:JSON.stringify({pgn: games.join("\\n\\n")})});
    return (await response.json()).imported;
  })()`);
  assert.equal(ids?.length, 106, "paging fixtures did not import");
  const oldest = ids[0], outsider = ids[105];
  await open("workbench", "database");
  await setField(".lib-search input", "Pager");
  await click(".lib-search button");
  const rows = () => evaluate('[...document.querySelectorAll(".lib-table [data-game-id]")].map(row => Number(row.dataset.gameId))');
  await waitFor(async () => (await rows()).length === 100, "the first page is not 100 games");
  assert.ok(!(await rows()).includes(oldest), "the 105th game is on the first page");
  assert.match(await evaluate('document.querySelector(".lib-more")?.textContent || ""'), /100 of 105/, "the count of shown games is missing");

  await clickText(".lib-more button", "Show more games");
  await waitFor(async () => (await rows()).length === 105, "the next page was not added");
  const listed = await rows();
  assert.equal(new Set(listed).size, 105, "a game is listed twice");
  assert.ok(!listed.includes(outsider), "the next page ignored the player filter");
  assert.equal(await evaluate('!!document.querySelector(".lib-more")'), false, "Show more stays with every game listed");

  await click(`[data-game-id="${oldest}"]`);
  await view("analysis");
  await waitFor(() => evaluate('document.querySelector(".recorded-board .panel-title")?.textContent.includes("Pager")'), "game 105 did not open");
  console.log("RBC_LIBRARY_PAGING_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_LIBRARY_PAGING_FAIL");
  process.exitCode = 1;
});
