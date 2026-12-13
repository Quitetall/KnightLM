// A tournament as a person runs one: models picked from the list Play offers
// (here a registered provider), Run plays it on the server, Pause stops it at
// the next move, Step advances it by hand, a token cap pauses it until it is
// cleared, a provider that fails forfeits its game, and a pairing opens its
// game in Play.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { withProvider } = require("./mock_provider");

// Every model plays the fool's mate (Black mates in four plies), `broken`
// has its key refused, and while `slow.on` each answer takes 700 ms.
const slow = { on: true };
function reply(say, { url, payload }) {
  if (url.endsWith("/models")) {
    return say.json(200, { data: [{ id: "slow-a" }, { id: "slow-b" }] });
  }
  if (payload.model === "broken") {
    return say.json(401, { error: { message: "bad key", type: "authentication_error" } });
  }
  const system = (payload.messages || []).find(message => message.role === "system")?.content || "";
  const field = name => (system.split("\n").find(line => line.startsWith(name)) || "").slice(name.length).trim();
  const legal = field("Legal moves:").split(/\s+/).filter(Boolean);
  const number = field("FEN:").split(" ").pop();
  const mate = { "1 white": "f3", "1 black": "e5", "2 white": "g4", "2 black": "Qh4#" }[number + " " + field("Your side:")];
  const move = legal.includes(mate) ? mate : legal[0];
  const answer = () => say.json(200, {
    id: "run", object: "chat.completion",
    choices: [{ index: 0, message: { role: "assistant", content: move }, finish_reason: "stop" }],
    usage: { prompt_tokens: 40, completion_tokens: 4 },
  });
  if (slow.on) setTimeout(answer, 700);
  else answer();
}

withProvider(0, reply, port => withBrowser(async ({ base, evaluate, click, setField, view, open }) => {
  const call = async (method, path, body) => {
    const response = await fetch(new URL(path, base), {
      method, headers: { "content-type": "application/json" }, body: body === undefined ? undefined : JSON.stringify(body),
    });
    assert.ok(response.ok, path + " returned " + response.status + ": " + await response.clone().text());
    return response.json();
  };
  const label = "Run fixture " + Date.now();
  const provider = await call("POST", "/api/providers", { label, base_url: `http://127.0.0.1:${port}/v1` });
  await call("POST", `/api/providers/${provider.id}/models`);
  const plies = async id => (await call("GET", "/api/ai/matches/" + id)).moves.length;
  const detail = id => call("GET", "/api/ai/tournaments/" + id);
  const log = () => evaluate('document.querySelector(".tournament-log")?.textContent || ""');
  const enabled = name => evaluate(`!document.querySelector(".tournament-${name}").disabled`);
  const action = async name => {
    await waitFor(() => enabled(name), name + " stayed disabled");
    const before = await log();
    await click(".tournament-" + name);
    await waitFor(async () => (await log()) !== before, name + " did not record an event");
  };
  const tick = async text => {
    const ticked = await evaluate(`(() => {
      const box = [...document.querySelectorAll(".tournament-seats label")].find(item => item.textContent.trim() === ${JSON.stringify(text)})?.querySelector("input");
      if (!box) return false;
      if (!box.checked) box.click();
      return box.checked;
    })()`);
    assert.ok(ticked, "no competitor offered as " + text);
  };
  const create = async (name, format, models, cap = "") => {
    await setField(".tournament-name", name);
    await setField(".tournament-format", format, "change");
    if (format === "swiss") await setField(".tournament-rounds", "1");
    await setField(".tournament-concurrency", "1");
    await setField(".tournament-concurrency", "1", "change");
    await setField(".tournament-cap", cap);
    await evaluate('[...document.querySelectorAll(".tournament-seat")].filter(box => box.checked).forEach(box => box.click())');
    for (const model of models) await tick(`${model} (${label})`);
    await waitFor(() => enabled("create"), "Create stayed disabled");
    await click(".tournament-create");
    await waitFor(() => evaluate(`document.querySelector(".tournament-row.active")?.textContent.includes(${JSON.stringify(name)})`), "the new tournament was not selected");
    const created = (await call("GET", "/api/ai/tournaments")).find(row => row.name === name);
    assert.equal(created.status, "Paused");
    return created;
  };

  await view("home");
  await open("workbench", "tournaments");
  // The list offers what Play offers, the registered provider's models with it.
  await waitFor(() => evaluate(`document.querySelector(".tournament-seats").textContent.includes(${JSON.stringify("slow-a (" + label + ")")})`),
    "the registered provider's models are not offered");
  assert.ok(await evaluate('document.querySelector(".tournament-seats").textContent.includes("Test bot (random moves)")'));
  assert.ok(await evaluate('document.querySelector(".tournament-rounds").closest("label").hidden'), "Rounds is for Swiss only");

  // Seats travel whole: the provider's id and the model.
  const cup = await create("Run cup", "swiss", ["slow-a", "slow-b"]);
  const seats = (await detail(cup.id)).tournament.schedule.entrants.map(entrant => entrant.seat);
  assert.deepEqual(seats.map(seat => seat.model).sort(), ["slow-a", "slow-b"]);
  assert.ok(seats.every(seat => seat.provider === "provider:" + provider.id));
  assert.equal(await evaluate('document.querySelector(".tournament-resume").textContent.trim()'), "Run");

  // Run plays on the server; Pause stops it at the next move.
  await action("resume");
  await waitFor(() => evaluate('document.querySelector(".tournament-step").disabled'), "Step waits for Pause");
  const game = cup.id + "-r1-b1";
  await waitFor(async () => (await call("GET", "/api/ai/matches")).some(row => row.id === game) && await plies(game) >= 1, "Run did not play");
  await action("pause");
  assert.equal((await detail(cup.id)).tournament.status, "Paused");
  const paused = await plies(game);
  await new Promise(done => setTimeout(done, 2000));
  assert.equal(await plies(game), paused, "a paused tournament kept playing");

  // Step advances one move by hand.
  await action("step");
  assert.equal(await plies(game), paused + 1, "Step did not play one move");
  slow.on = false;
  if ((await detail(cup.id)).tournament.status !== "Finished") await action("resume");
  await waitFor(async () => (await detail(cup.id)).tournament.status === "Finished", "the tournament never finished", 60000);
  await waitFor(() => evaluate('document.querySelector(".pairings")?.textContent.includes("0-1 · By checkmate")'), "the result is not listed");
  // Four moves at 44 tokens; a move asked for as Pause came in is spent too.
  const spent = Number((await evaluate('document.querySelector(".tournament-status").textContent')).match(/Tokens: (\d+)/)?.[1]);
  assert.ok(spent >= 176, "tokens spent: " + spent);

  // A token cap pauses the tournament after the game that reaches it.
  const capped = await create("Capped cup", "double-round-robin", ["slow-a", "slow-b"], "100");
  await action("resume");
  await waitFor(async () => (await detail(capped.id)).tournament.budget.spent_tokens > 0, "the capped tournament did not play");
  await waitFor(() => evaluate('document.querySelector(".tournament-status")?.textContent.includes("Tokens: 176 of 100")'), "spent against cap is not shown");
  const stopped = await detail(capped.id);
  assert.equal(stopped.tournament.status, "Paused");
  assert.equal(stopped.tournament.schedule.rounds.flatMap(round => round.games).filter(game => game.outcome).length, 1);
  assert.ok(await evaluate('document.querySelector(".tournament-resume").disabled && document.querySelector(".tournament-step").disabled'),
    "a spent budget offers neither Run nor Step");
  // Clearing the cap lets it go on to the end.
  await setField(".tournament-cap-edit", "");
  await click(".tournament-cap-save");
  await waitFor(() => evaluate('/Tokens: \\d+$/.test(document.querySelector(".tournament-tokens")?.textContent.trim() || "")'), "the cap was not cleared");
  await action("resume");
  await waitFor(async () => (await detail(capped.id)).tournament.status === "Finished", "the uncapped tournament never finished", 60000);

  // A provider that fails forfeits its game, and the tournament still ends.
  const failing = await call("POST", "/api/ai/tournaments", {
    name: "Failing cup", format: "double-round-robin", concurrency: 1,
    competitors: [{ provider: "provider:" + provider.id, model: "slow-a" }, { provider: "provider:" + provider.id, model: "broken" }],
  });
  await click(".tournament-refresh");
  await waitFor(() => evaluate('[...document.querySelectorAll(".tournament-row")].some(row => row.textContent.includes("Failing cup"))'), "not listed");
  await evaluate('[...document.querySelectorAll(".tournament-row")].find(row => row.textContent.includes("Failing cup")).click()');
  await action("resume");
  await waitFor(async () => (await detail(failing.id)).tournament.status === "Finished", "a failing provider stalled the tournament", 60000);
  await waitFor(() => evaluate('[...document.querySelectorAll(".pairing")].filter(item => item.textContent.includes("Forfeit: the provider failed")).length === 2'),
    "the forfeits are not listed");
  const ratings = await call("GET", "/api/ai/ratings");
  assert.ok(!ratings.some(row => row.competitor.endsWith(":broken")), "a forfeit was rated");

  // A pairing opens its game in Play.
  await click(".pairing-open");
  await view("play");
  console.log("AI_TOURNAMENT_RUN_PASS");
}, { width: 1500, height: 1000 })).catch(error => {
  console.error(error);
  console.log("AI_TOURNAMENT_RUN_FAIL");
  process.exitCode = 1;
});
