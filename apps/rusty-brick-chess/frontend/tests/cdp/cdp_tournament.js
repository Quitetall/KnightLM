const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

// RBCUI-PLAY-10. Step a tournament by hand, then Run it to the end on the
// server, for every format, against the isolated runner's deterministic
// provider (every game is the fool's mate, so Black wins in four plies).
withBrowser(async ({ base, evaluate, click, view, open }) => {
  const fixture = process.env.RBC_CDP_TOURNAMENT_FIXTURE === "1";
  const api = async (path, body) => {
    const response = await fetch(new URL("/api/ai/" + path, base), body === undefined ? {} : {
      method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body),
    });
    assert.ok(response.ok, path + " returned " + response.status + ": " + await response.clone().text());
    return response.json();
  };
  const rows = id => api("matches").then(matches => matches.filter(row => row.id.startsWith(id + "-r")));
  const log = () => evaluate('document.querySelector(".tournament-log")?.textContent || ""');
  const details = id => api("tournaments/" + id);
  const models = ["Alpha", "Beta", "Gamma", "Delta"];
  const competitor = model => "llm:fixture:" + model;

  await view("home");
  await open("workbench", "tournaments");
  await evaluate(`(() => {
    const makeUrl = URL.createObjectURL;
    URL.createObjectURL = function(blob) {
      window.tournamentPgn = blob.text();
      return makeUrl.call(this, blob);
    };
    HTMLAnchorElement.prototype.click = function() { window.tournamentFile = this.download; };
  })()`);

  const action = async name => {
    await waitFor(() => evaluate(`!document.querySelector(".tournament-${name}").disabled`), name + " stayed disabled");
    const before = await log();
    await click(".tournament-" + name);
    await waitFor(async () => (await log()) !== before, name + " did not record an event");
  };
  const choose = async name => {
    await waitFor(() => evaluate(`[...document.querySelectorAll(".tournament-row")].some(row => row.textContent.includes(${JSON.stringify(name)}))`),
      "the tournament is not listed: " + name);
    await evaluate(`[...document.querySelectorAll(".tournament-row")].find(row => row.textContent.includes(${JSON.stringify(name)})).click()`);
    await waitFor(() => evaluate(`document.querySelector(".tournament-row.active")?.getAttribute("aria-pressed") === "true"
      && document.querySelector(".tournament-row.active").textContent.includes(${JSON.stringify(name)})`), "could not select " + name);
  };

  for (const [format, field, total] of [
    ["double-round-robin", models, 12],
    ...(fixture ? [["swiss", models.slice(0, 2), 3], ["knockout", models, 3]] : []),
  ]) {
    const name = "Fixture " + format;
    // The form offers only the models the runner has; four fixture seats on
    // the default endpoint are made through the API, as structured seats.
    const created = await api("tournaments", {
      name, format, rounds: format === "swiss" ? 3 : undefined, concurrency: 8,
      competitors: field.map(model => ({ provider: "fixture", model })),
    });
    assert.equal(created.status, "Paused", "a new tournament waits for Run");
    const id = created.id;
    await click(".tournament-refresh");
    await choose(name);
    assert.deepEqual(await rows(id), []);

    // Step: the first round's games start, by hand.
    await action("step");
    const started = await rows(id);
    assert.equal(started.length, Math.floor(field.length / 2), "Step did not create matches");
    for (const row of started) {
      const game = await api("matches/" + row.id);
      assert.equal(game.moves.length, 0);
      assert.ok(game.legal_moves.includes("e4"), "match lacks a legal starting position");
      assert.equal(game.white.provider, "fixture");
      assert.equal(game.black.provider, "fixture");
      assert.ok(field.includes(game.white.model) && field.includes(game.black.model));
    }
    await waitFor(() => evaluate(`document.querySelectorAll(".pairing").length === ${started.length}`), "pairings did not render");
    assert.match(await log(), new RegExp(started.length + " started"));

    if (fixture) {
      // Run: the server plays every round to the end on its own.
      await action("resume");
      await waitFor(async () => (await details(id)).tournament.status === "Finished", format + " never finished", 90000);
      const detail = await details(id);
      assert.equal((await rows(id)).length, total, "duplicate or missing matches");
      const games = detail.tournament.schedule.rounds.flatMap(round => round.games);
      assert.equal(games.length, total);
      const scores = new Map(field.map(model => [competitor(model), { wins: 0, faced: [] }]));
      for (const game of games) {
        assert.equal(game.outcome, "Black");
        scores.get(game.black).wins++;
        scores.get(game.black).faced.push(game.white);
        scores.get(game.white).faced.push(game.black);
      }
      for (const standing of detail.standings) {
        const expected = scores.get(standing.competitor);
        assert.equal(standing.points, expected.wins);
        assert.equal(standing.wins, expected.wins);
        assert.equal(standing.buchholz, [...expected.faced].reduce((n, player) => n + scores.get(player).wins, 0));
      }
      assert.ok(detail.matches.flat().every(game => game?.termination === "checkmate"), "every game has its match");
      // Every round is listed, and every game says how it ended.
      await waitFor(() => evaluate(`document.querySelectorAll(".tournament-round").length === ${detail.tournament.schedule.rounds.length}`
        + ` && document.querySelectorAll(".pairing").length === ${total}`), "not every round is listed");
      await waitFor(() => evaluate('document.querySelector(".pairings")?.textContent.includes("0-1 · By checkmate")'), "result missing from pairing");
      assert.ok(await evaluate('document.querySelector(".tournament-status")?.textContent.includes("Finished")'), "status line");
      assert.ok(await evaluate('document.querySelector(".tournament-resume").disabled && document.querySelector(".tournament-step").disabled'),
        "a finished tournament offers neither Run nor Step");
    }
    await evaluate('window.tournamentFile = null');
    await click(".tournament-export");
    await waitFor(() => evaluate('window.tournamentFile === "match.pgn"'), "PGN download missing");
    const pgn = await evaluate("window.tournamentPgn");
    assert.ok(pgn.includes(`[Event "${name}"]`));
    if (fixture) assert.equal((pgn.match(/1\. f3 e5 2\. g4 Qh4# 0-1/g) || []).length, total);
    console.log(JSON.stringify({ format, started: started.map(row => row.id), completed: fixture ? total : null }));
  }

  // A pairing opens its game in Play.
  if (fixture) {
    await click(".pairing-open");
    await view("play");
    await waitFor(() => evaluate('document.querySelector("main").textContent.includes("Qh4")'), "the game did not open in Play");
  }
  console.log("AI_TOURNAMENT_PASS");
}).catch(error => {
  console.error(error);
  console.log("AI_TOURNAMENT_FAIL");
  process.exitCode = 1;
});
