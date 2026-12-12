// The leaderboard: what it computes for each rated competitor, the models that
// played without a rating, a ladder that fills in from a real tournament, and
// its CSV and JSON exports.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ base, evaluate, click, setField, view, open }) => {
  const api = async (path, body) => {
    const response = await fetch(new URL("/api/ai/" + path, base), body === undefined ? {} : {
      method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body),
    });
    assert.ok(response.ok, path + " returned " + response.status);
    return response.json();
  };
  await view("home");
  await open("workbench", "tournaments");
  await waitFor(() => evaluate('!!document.querySelector(".leaderboard") && !!document.querySelector(".tournaments")'), "the leaderboard or the tournament panel is missing");
  const rows = table => evaluate(`[...document.querySelectorAll("${table} tbody tr")].map(row => [...row.cells].map(cell => cell.textContent.trim()))`);
  const shows = async (table, expected, label) => {
    try {
      await waitFor(async () => JSON.stringify(await rows(table)) === JSON.stringify(expected), label);
    } catch {
      throw new Error(label + ": " + JSON.stringify(await rows(table)));
    }
  };

  const columns = await evaluate('[...document.querySelectorAll(".leaderboard-table thead th")].map(cell => cell.textContent.trim())');
  for (const column of ["Rating", "RD", "Conservative", "Change", "Games", "Legal rate", "Retried moves", "Errors", "Avg. latency", "Time", "Turns", "Tokens"]) {
    assert.ok(columns.includes(column), "the leaderboard has no column " + column);
  }

  // The harness supplies independently known ratings, turns and move attempts.
  if (process.env.RBC_CDP_SEEDED_LEADERBOARD === "1") {
    const quartz = ["Quartz (fixture)", "1701", "50", "1601", "—", "8", "50%", "1", "0", "0 ms", "—", "2", "50"];
    const zinc = ["Zinc (fixture)", "1550", "110", "1330", "—", "4", "100%", "0", "0", "—", "—", "0", "0"];
    await shows(".leaderboard-table", [quartz, zinc], "fixture ratings or usage differ");
    await setField(".board-filter", "qUaRtZ");
    await shows(".leaderboard-table", [quartz], "case-insensitive filter");
    await setField(".board-filter", "unmatched model");
    await shows(".leaderboard-table", [], "empty filtered ladder");
    await setField(".board-filter", "");
    await shows(".leaderboard-table", [quartz, zinc], "filter clear");
    console.log("Verified seeded ratings, usage, filter, and empty state");
  }

  // A real tournament: when its round closes, both models are on the ladder.
  const created = await api("tournaments", {
    name: "Leaderboard cup", format: "swiss", rounds: 1, concurrency: 1,
    competitors: [{ provider: "fixture", model: "Onyx" }, { provider: "fixture", model: "Jade" }],
  });
  await click(".tournament-refresh");
  await waitFor(() => evaluate('[...document.querySelectorAll(".tournament-row")].some(row => row.textContent.includes("Leaderboard cup"))'), "the tournament is not listed");
  await evaluate('[...document.querySelectorAll(".tournament-row")].find(row => row.textContent.includes("Leaderboard cup")).click()');
  await waitFor(() => evaluate('!document.querySelector(".tournament-resume").disabled'), "Run stayed disabled");
  assert.equal(await evaluate('document.querySelector(".tournament-resume").textContent.trim()'), "Run");
  await click(".tournament-resume");
  await waitFor(async () => (await api("tournaments/" + created.id)).tournament.status === "Finished", "the tournament never finished", 100000);
  const rated = await api("ratings");
  for (const model of ["Onyx", "Jade"]) {
    const row = rated.find(row => row.competitor === "llm:fixture:" + model);
    assert.ok(row && row.games === 1, model + " is not rated from its game: " + JSON.stringify(rated));
  }
  await waitFor(async () => {
    const names = (await rows(".leaderboard-table")).map(cells => cells[0]);
    return names.includes("Onyx (fixture)") && names.includes("Jade (fixture)");
  }, "the ladder did not fill in from the tournament");

  // Exports carry every line, rated or not.
  await evaluate(`(() => {
    window.exported = {};
    const makeUrl = URL.createObjectURL;
    URL.createObjectURL = function(blob) { window.lastBlob = blob.text(); return makeUrl.call(this, blob); };
    HTMLAnchorElement.prototype.click = function() { window.exported[this.download] = window.lastBlob; };
  })()`);
  await click(".leaderboard-csv");
  await waitFor(() => evaluate('!!window.exported["leaderboard.csv"]'), "no CSV download");
  const csv = await evaluate('window.exported["leaderboard.csv"]');
  assert.ok(csv.startsWith("name,competitor,model,rating"), csv.slice(0, 80));
  assert.ok(csv.includes("llm:fixture:Onyx") && csv.includes("llm:fixture:Jade"), "the CSV lacks the rated models");
  await click(".leaderboard-json");
  await waitFor(() => evaluate('!!window.exported["leaderboard.json"]'), "no JSON download");
  const lines = JSON.parse(await evaluate('window.exported["leaderboard.json"]'));
  assert.ok(lines.some(line => line.competitor === "llm:fixture:Onyx" && line.games === 1), "the JSON lacks Onyx");

  // Recomputing from the rated games gives the tournament's models the same
  // ratings. (The seeded rows have no games behind them, so they go.)
  const played = async () => (await rows(".leaderboard-table")).filter(cells => /^(Onyx|Jade) /.test(cells[0]));
  const before = await played();
  await click(".leaderboard-rebuild");
  await waitFor(() => evaluate('document.body.textContent.includes("Ratings recomputed")'), "the rebuild did not report");
  await waitFor(async () => JSON.stringify(await played()) === JSON.stringify(before), "a rebuild changed the ratings");
  console.log("AI_LEADERBOARD_PASS");
}, { width: 1500, height: 1000 }).catch(error => {
  console.error(error);
  console.log("AI_LEADERBOARD_FAIL");
  process.exitCode = 1;
});
