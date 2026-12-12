// The leaderboard: what it computes for each rated competitor, the models that
// played without a rating, a ladder that fills in from a real tournament, and
// its CSV and JSON exports.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { withProvider } = require("./mock_provider");

// A registered provider whose models play the fool's mate: Black mates in
// four plies, so a game is over at once.
function foolsMate(say, { url, payload }) {
  if (url.endsWith("/models")) return say.json(200, { data: [{ id: "Onyx" }, { id: "Jade" }] });
  const system = (payload.messages || []).find(message => message.role === "system")?.content || "";
  const field = name => (system.split("\n").find(line => line.startsWith(name)) || "").slice(name.length).trim();
  const legal = field("Legal moves:").split(/\s+/).filter(Boolean);
  const mate = { "1 white": "f3", "1 black": "e5", "2 white": "g4", "2 black": "Qh4#" }[field("FEN:").split(" ").pop() + " " + field("Your side:")];
  say.json(200, {
    id: "board", object: "chat.completion",
    choices: [{ index: 0, message: { role: "assistant", content: legal.includes(mate) ? mate : legal[0] }, finish_reason: "stop" }],
    usage: { prompt_tokens: 40, completion_tokens: 4 },
  });
}

withProvider(0, foolsMate, port => withBrowser(async ({ base, evaluate, click, setField, view, open }) => {
  const call = async (method, path, body) => {
    const response = await fetch(new URL(path, base), {
      method, headers: { "content-type": "application/json" }, body: body === undefined ? undefined : JSON.stringify(body),
    });
    assert.ok(response.ok, path + " returned " + response.status);
    return response.json();
  };
  const api = (path, body) => call(body === undefined ? "GET" : "POST", "/api/ai/" + path, body);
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
  const label = "Board fixture " + Date.now();
  const provider = await call("POST", "/api/providers", { label, base_url: `http://127.0.0.1:${port}/v1` });
  const seat = model => ({ provider: "provider:" + provider.id, model });
  const created = await api("tournaments", {
    name: "Leaderboard cup", format: "swiss", rounds: 1, concurrency: 1,
    competitors: [seat("Onyx"), seat("Jade")],
  });
  await click(".tournament-refresh");
  await waitFor(() => evaluate('[...document.querySelectorAll(".tournament-row")].some(row => row.textContent.includes("Leaderboard cup"))'), "the tournament is not listed");
  await evaluate('[...document.querySelectorAll(".tournament-row")].find(row => row.textContent.includes("Leaderboard cup")).click()');
  await waitFor(() => evaluate('!document.querySelector(".tournament-resume").disabled'), "Run stayed disabled");
  assert.equal(await evaluate('document.querySelector(".tournament-resume").textContent.trim()'), "Run");
  await click(".tournament-resume");
  await waitFor(async () => (await api("tournaments/" + created.id)).tournament.status === "Finished", "the tournament never finished");
  const rated = await api("ratings");
  const id = model => `llm:provider:${provider.id}:${model}`;
  for (const model of ["Onyx", "Jade"]) {
    const row = rated.find(row => row.competitor === id(model));
    assert.ok(row && row.games === 1, model + " is not rated from its game: " + JSON.stringify(rated));
  }
  // Named by the provider's label, not its id; four moves of 44 tokens.
  await waitFor(async () => {
    const names = (await rows(".leaderboard-table")).map(cells => cells[0]);
    return names.includes(`Onyx (${label})`) && names.includes(`Jade (${label})`);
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
  assert.ok(csv.includes(id("Onyx")) && csv.includes(id("Jade")), "the CSV lacks the rated models");
  await click(".leaderboard-json");
  await waitFor(() => evaluate('!!window.exported["leaderboard.json"]'), "no JSON download");
  const lines = JSON.parse(await evaluate('window.exported["leaderboard.json"]'));
  assert.ok(lines.some(line => line.competitor === id("Onyx") && line.games === 1 && line.moves === 2), "the JSON lacks Onyx");

  // Recomputing from the rated games gives the tournament's models the same
  // ratings. (The seeded rows have no games behind them, so they go.)
  const played = async () => (await rows(".leaderboard-table")).filter(cells => cells[0].startsWith("Onyx (") || cells[0].startsWith("Jade ("));
  const before = await played();
  await click(".leaderboard-rebuild");
  await waitFor(() => evaluate('document.body.textContent.includes("Ratings recomputed")'), "the rebuild did not report");
  await waitFor(async () => JSON.stringify(await played()) === JSON.stringify(before), "a rebuild changed the ratings");
  console.log("AI_LEADERBOARD_PASS");
}, { width: 1500, height: 1000 })).catch(error => {
  console.error(error);
  console.log("AI_LEADERBOARD_FAIL");
  process.exitCode = 1;
});
