// The context inspector: what was sent with a turn, the live rebuild for the
// board on screen and the drift warning between them, Replay, a context the
// model refuses as too long, and an older turn stored before full prompts were
// kept. The model is scripted here, on RBC_CDP_PROVIDER_PORT (8100 by default);
// the app's MODEL_URL must point at it, and the app must run on this computer
// (the older-turn fixture is written into its database file).
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { withProvider, plainTurn } = require("./mock_provider");
const { createHash, randomUUID } = require("node:crypto");
const { DatabaseSync } = require("node:sqlite");

function reply(say, request) {
  if (request.user === "oversize context fixture") {
    return say.json(400, { error: { message: "maximum context length exceeded", code: "context_length_exceeded" } });
  }
  plainTurn(say, request);
}

withProvider(Number(process.env.RBC_CDP_PROVIDER_PORT || 8100), reply, () => withBrowser(async ({
  command, evaluate, click, clickText, press, setField, view, open, watchFetch, fetched,
}) => {
  const analysisAt = async fen => {
    await open("workbench", "analysis");
    await click("[data-analysis-view=detailed]");
    await waitFor(() => evaluate('!!document.querySelector(".recorded-board .load input")'), "the position field is missing");
    await setField(".recorded-board .load input", fen);
    await click(".recorded-board .load button");
    await waitFor(() => evaluate(`document.querySelector(".recorded-board .fen-line code")?.textContent === ${JSON.stringify(fen)}`), "the position did not load: " + fen);
  };
  const session = () => evaluate('localStorage.getItem("rbc.ai.session")');
  const newChat = async () => {
    const previous = await session();
    await press("button", "New chat");
    await waitFor(async () => {
      const current = await session();
      return current && current !== previous && await evaluate('!!document.querySelector(".chat-input textarea")');
    }, "New chat did not start a conversation");
  };
  const send = async text => {
    await setField(".chat-input textarea", text);
    await press(".chat-input button", "Send");
  };
  const inspector = () => evaluate('document.querySelector(".context-inspector")?.textContent || ""');
  // "<sha8> · <tokens> tokens · <n> sections"
  const header = () => evaluate('[...document.querySelectorAll(".context-inspector .muted")].find(row => /tokens/.test(row.textContent))?.textContent.trim() || ""');
  const sha = text => (text.match(/^[0-9a-f]{8}/) || [""])[0];

  await view("home");
  await analysisAt("8/8/8/8/8/2k5/5R2/7K w - - 0 1");
  await open("workbench", "assistant");
  await newChat();
  await clickText("button", "Context");
  await waitFor(async () => (await inspector()).includes("no context yet"), "a chat with no turn did not say it has no context");
  await clickText("button", "Context");

  // The context is stored with the finished turn.
  await send("stream please");
  await waitFor(() => evaluate('!document.querySelector(".chat-msg.streaming") && document.querySelectorAll(".chat-msg.assistant").length > 0'), "the turn did not finish");
  await clickText("button", "Context");
  await waitFor(async () => /^[0-9a-f]{8} .*\d+ tokens.*\d+ sections/.test(await header()), "the sent context has no sha, token count or sections");
  const sent = await header();
  assert.ok(await evaluate('document.querySelectorAll(".context-section").length > 0 && !!document.querySelector(".context-inspector pre")'), "the sent context shows no sections or canonical text");

  // On another board, Live rebuilds the context, Sent keeps what went with the
  // turn, and the drift warning says they differ.
  await analysisAt("8/8/8/8/8/2k5/6R1/7K w - - 0 1");
  await open("workbench", "assistant");
  await waitFor(() => evaluate('document.querySelectorAll(".chat-msg.assistant").length > 0'), "the conversation did not come back");
  await clickText("button", "Context");
  await clickText("button", "Live");
  await waitFor(async () => {
    const rebuilt = await header();
    return /tokens/.test(rebuilt) && sha(rebuilt) !== sha(sent);
  }, "Live did not rebuild the context for the new board");
  const live = await header();
  await clickText("button", "Sent");
  await waitFor(async () => sha(await header()) === sha(sent), "Sent did not go back to the stored context");
  await waitFor(() => evaluate('!!document.querySelector(".context-drift")'), "no drift warning between the sent and the live context");

  // Replay rebuilds the stored turn for the board on screen.
  const replayRoute = "/api/ai/sessions/{id}/replay/{seq}";
  await watchFetch(replayRoute);
  await clickText("button", "Replay");
  await waitFor(() => evaluate('[...document.querySelectorAll(".context-inspector .muted")].some(row => /replay/.test(row.textContent) && /identical|differs/.test(row.textContent))'), "Replay did not report");
  await waitFor(async () => (await fetched(replayRoute))[0]?.response, "the replay answer was not seen");
  const [{ response: replayed }] = await fetched(replayRoute);
  assert.ok(String(replayed.rebuilt_sha256 || "").startsWith(sha(live)) && String(replayed.stored_sha256 || "").startsWith(sha(sent)),
    "Replay did not compare the stored context with the board on screen: " + JSON.stringify(replayed));

  await send("oversize context fixture");
  await waitFor(() => evaluate('/context|too long|shorten/i.test(document.querySelector(".chat-msg.error")?.textContent || "")'), "a context the model refused as too long was not explained");

  // A turn stored with context data only, as older builds kept it. No route
  // writes a turn the server did not run, so it goes into the database file.
  await newChat();
  const id = await session();
  const file = await evaluate(`fetch("/api/databases").then(answer => answer.json())
    .then(databases => databases.find(database => database.current)?.path || "")`);
  assert.ok(file, "the app did not say which database it has open");
  const data = JSON.stringify({position: {fen: "8/8/8/8/8/2k5/5R2/7K w - - 0 1"}});
  const db = new DatabaseSync(file);
  try {
    db.exec("PRAGMA busy_timeout = 5000");
    db.prepare(`INSERT INTO ai_turns (id, session_id, seq, role, content, context_json, context_sha256, created)
      SELECT ?, ?, COALESCE(MAX(seq), 0) + 1, 'assistant', 'Older fixture', ?, ?, CAST(strftime('%s','now') AS INTEGER)
      FROM ai_turns WHERE session_id = ?`)
      .run(randomUUID(), id, data, createHash("sha256").update(data).digest("hex"), id);
  } finally {
    db.close();
  }
  await command("Page.reload");
  await waitFor(() => evaluate(`performance.getEntriesByType("navigation")[0]?.type === "reload"
    && document.querySelector("main")?.dataset.view === "assistant"
    && document.querySelector(".chat-messages")?.textContent.includes("Older fixture")`), "the older turn did not load after a reload");
  await clickText("button", "Context");
  await waitFor(() => evaluate('document.querySelector(".context-inspector")?.textContent.includes("older turn") && document.querySelector(".context-inspector pre")?.textContent.includes("5R2")'), "the older turn's saved context did not show");
  console.log("AI_CONTEXT_PASS");
}, { width: 1500, height: 1000 })).catch(error => {
  console.error(error);
  console.log("AI_CONTEXT_FAIL");
  process.exitCode = 1;
});
