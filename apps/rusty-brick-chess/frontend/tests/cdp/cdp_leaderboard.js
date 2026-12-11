// The leaderboard and the tournament panel: a ladder that reflects real games,
// and a tournament you can start, pause and step from the UI.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ evaluate, press, setField, view, open }) => {
  await view("home");
  await open("workbench", "tournaments");
  await waitFor(() => evaluate('!!document.querySelector(".leaderboard") && !!document.querySelector(".tournaments")'), "the leaderboard or the tournament panel is missing");

  // The harness supplies independently known ratings, turns and move attempts.
  if (process.env.RBC_CDP_SEEDED_LEADERBOARD === "1") {
    const rows = () => evaluate('[...document.querySelectorAll(".leaderboard-table tbody tr")].map(row => [...row.cells].map(cell => cell.textContent.trim()))');
    const shows = async (expected, label) => {
      try {
        await waitFor(async () => JSON.stringify(await rows()) === JSON.stringify(expected), label);
      } catch {
        throw new Error(label + ": " + JSON.stringify(await rows()));
      }
    };
    const quartz = ["llm:fixture:Quartz", "1701", "50", "1601", "8", "50%", "2", "50"];
    const zinc = ["llm:fixture:Zinc", "1550", "110", "1330", "4", "100%", "0", "0"];
    await shows([quartz, zinc], "fixture ratings or usage differ");
    await setField(".board-filter", "qUaRtZ");
    await shows([quartz], "case-insensitive filter");
    await setField(".board-filter", "unmatched model");
    await shows([], "empty filtered ladder");
    await setField(".board-filter", "");
    await shows([quartz, zinc], "filter clear");
    console.log("Verified seeded ratings, usage, filter, and empty state");
  }

  // The create control is a form: a name, a format and the competitors.
  await setField(".tournament-name", "Leaderboard cup");
  await setField(".tournament-competitors", "llm:a:v1, llm:b:v1, llm:c:v1, llm:d:v1");
  await press("button", "New round robin");
  await waitFor(() => evaluate('document.querySelectorAll(".tournament-list .tournament-row").length >= 1'), "the tournament was not created");
  const log = () => evaluate('[...document.querySelectorAll(".tournament-log li")].map(item => item.textContent.trim()).filter(Boolean).join(" | ")');
  await press("button", "Step");
  await waitFor(async () => /started \d+ game/.test(await log()), "Step did not start any game");
  await press("button", "Pause");
  await waitFor(async () => /paused/.test(await log()), "Pause did not pause the tournament");
  await waitFor(() => evaluate('document.querySelectorAll(".standings-table tbody tr").length >= 2'), "the standings are missing");
  const columns = await evaluate('[...document.querySelectorAll(".leaderboard-table thead th")].map(cell => cell.textContent.trim())');
  for (const column of ["Legal rate", "Turns", "Tokens"]) assert.ok(columns.includes(column), "the leaderboard has no column " + column);
  console.log("AI_LEADERBOARD_PASS");
}, { width: 1500, height: 1000 }).catch(error => {
  console.error(error);
  console.log("AI_LEADERBOARD_FAIL");
  process.exitCode = 1;
});
