// Streaming, Stop, steering a running turn, tool cards, reasoning, Regenerate, the composer's own
// settings and the conversation's token ceiling. The model is scripted here, on
// RBC_CDP_PROVIDER_PORT (8100 by default); the app's MODEL_URL must point at it.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { withProvider, plainTurn } = require("./mock_provider");

const DELAY = 400;

function reply(say, request) {
  if (request.user === "stall please") return say.text("one chunk, then stalled");
  if (request.user === "steer the board list" && !request.sawTool) {
    // Long enough for the browser to steer before the tool round ends.
    say.text("looking ");
    const later = setTimeout(() => {
      say.toolCall("list_boards", {});
      say.end("tool_calls", [5, 2]);
    }, 2500);
    say.onClose(() => clearTimeout(later));
    return;
  }
  if (request.user === "only the Najdorf") return say.words("the Najdorf it is", DELAY, [7, 4]);
  if (request.user === "stream please") {
    // Streams until Stop, so the browser has time to see a partial answer.
    say.text("the position is ");
    const more = setInterval(() => say.text("quiet "), DELAY);
    say.onClose(() => clearInterval(more));
    return;
  }
  if (!/board/i.test(request.user) || request.sawTool) say.reasoning("Consider the legal alternatives.");
  plainTurn(say, request, DELAY);
}

withProvider(Number(process.env.RBC_CDP_PROVIDER_PORT || 8100), reply, () => withBrowser(async ({
  command, evaluate, clickText, press, setField, view, open, watchFetch, fetched,
}) => {
  const button = () => evaluate('document.querySelector(".chat-input button")?.textContent.trim()');
  const streaming = () => evaluate('document.querySelector(".chat-msg.streaming")?.textContent.trim() || ""');
  const replies = () => evaluate('document.querySelectorAll(".chat-msg.assistant").length');
  const idle = label => waitFor(async () => await button() === "Send", label);
  const send = async text => {
    await setField(".chat-input textarea", text);
    await press(".chat-input button", "Send");
  };

  await view("home");
  await open("workbench", "assistant");
  await clickText("button", "New chat");
  await waitFor(() => evaluate('!!document.querySelector(".chat-input textarea") && !!localStorage.getItem("rbc.ai.session")'), "New chat did not open");

  // Text shows up before the turn ends, and Stop ends it.
  await send("stream please");
  await waitFor(async () => (await streaming()).length > 0, "no text arrived mid-turn");
  assert.equal(await button(), "Stop", "the button is not Stop while a turn runs");
  await clickText(".chat-input button", "Stop");
  await waitFor(() => evaluate('/cancel/i.test(document.querySelector(".chat-msg.error")?.textContent || "")'), "Stop did not end the turn as cancelled");
  await idle("the button did not return to Send after Stop");

  // Stop also ends a turn whose provider has gone quiet, and promptly.
  await send("stall please");
  await waitFor(async () => (await streaming()).includes("one chunk, then stalled"), "the stalled provider's first chunk did not show");
  await clickText(".chat-input button", "Stop");
  const stopped = Date.now();
  await idle("Stop did not cancel a stalled provider stream");
  assert.ok(Date.now() - stopped < 8000, "Stop took more than 8 seconds to cancel a stalled stream");

  // Stop with a steer the turn never read gives it back to the box; it does
  // not start another turn.
  await send("stall please");
  await waitFor(async () => (await streaming()).includes("one chunk, then stalled"), "the stalled turn did not start");
  await setField(".chat-input textarea", "keep this for later");
  await press(".composer-steer", "Add to answer");
  await waitFor(() => evaluate('[...document.querySelectorAll(".chat-msg.steer")].some(e => e.textContent.includes("keep this for later"))'), "the steer was not shown as queued");
  await clickText(".chat-input button", "Stop");
  await idle("Stop with a queued steer did not end the turn");
  await waitFor(() => evaluate('document.querySelector(".chat-input textarea").value === "keep this for later"'), "the unread steer did not come back to the box");
  await new Promise(resolve => setTimeout(resolve, 1500));
  assert.equal(await button(), "Send", "Stop with a queued steer started another turn");
  assert.equal(await evaluate('[...document.querySelectorAll(".chat-msg.user")].filter(e => e.textContent.includes("keep this for later")).length'), 0, "the unread steer was sent after Stop");
  await setField(".chat-input textarea", "");

  // A message typed while the turn runs is queued, read before the next
  // round, and kept in the transcript between the question and the answer.
  await send("steer the board list");
  await waitFor(async () => (await streaming()).includes("looking"), "the steered turn did not start");
  await setField(".chat-input textarea", "only the Najdorf");
  await press(".composer-steer", "Add to answer");
  await waitFor(() => evaluate('[...document.querySelectorAll(".chat-msg.steer")].some(e => e.textContent.includes("only the Najdorf"))'), "the steer was not shown as queued");
  assert.equal(await evaluate('document.querySelector(".chat-input textarea").value'), "", "the steer stayed in the box");
  await waitFor(() => evaluate('document.querySelector(".chat-msg.steer .steer-state")?.textContent.includes("read by the assistant")'), "the turn never read the steer");
  await idle("the steered turn did not finish");
  await waitFor(() => evaluate('[...document.querySelectorAll(".chat-msg.assistant")].some(e => e.textContent.includes("the Najdorf it is"))'), "the answer did not follow the steer");
  const order = await evaluate('[...document.querySelectorAll(".chat-msg.user")].map(e => e.textContent).slice(-2).join(" | ")');
  assert.match(order, /steer the board list.*\|.*only the Najdorf/, "the steer is not stored after its question: " + order);

  // A turn with a tool round: its tool card, the token usage and the reasoning.
  await send("which boards do I have");
  await waitFor(() => evaluate('document.querySelectorAll(".tool-card").length > 0'), "no tool card");
  await waitFor(() => evaluate('[...document.querySelectorAll(".muted")].some(e => /\\bin\\b/.test(e.textContent) && /\\bout\\b/.test(e.textContent))'), "no token usage");
  await idle("the tool turn did not finish");
  await waitFor(() => evaluate('!!document.querySelector(".chat-reasoning")'), "no stored reasoning");
  await evaluate('document.querySelector(".chat-reasoning").open = true');
  assert.match(await evaluate('document.querySelector(".chat-reasoning").textContent'), /legal alternatives/, "stored reasoning did not render");

  const before = await replies();
  await press(".composer-controls button", "Regenerate");
  const done = count => async () => await replies() === count
    && await evaluate('document.querySelector(".composer-send")?.textContent.trim() === "Send"');
  await waitFor(done(before + 1), "Regenerate did not add a reply");

  // The composer's model and temperature go with the request. Shift+Enter is a
  // new line, Enter sends.
  const sendRoute = "/api/ai/sessions/{id}/send";
  await watchFetch(sendRoute);
  await setField(".temperature", "0.7");
  await setField(".model-override", "fixture-custom");
  await setField(".chat-input textarea", "normal response");
  await evaluate('document.querySelector(".composer").focus()');
  const enter = async modifiers => {
    await command("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13, modifiers });
    await command("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, modifiers });
  };
  await enter(8);
  assert.ok(await evaluate('document.querySelector(".composer").value.includes("\\n")'), "Shift+Enter did not start a new line");
  await enter(0);
  await waitFor(done(before + 2), "Enter did not send");
  const [sent] = await fetched(sendRoute);
  assert.ok(sent?.request.model === "fixture-custom" && sent.request.temperature === 0.7, "composer settings were not sent: " + JSON.stringify(sent));

  // A ceiling at what the conversation has spent stops the next send and says
  // why; lifting it lets the conversation go on.
  const used = await evaluate('fetch("/api/ai/sessions/" + localStorage.getItem("rbc.ai.session")).then(r => r.json()).then(s => s.tokens_used)');
  assert.ok(used > 0, "the turns spent no tokens: " + used);
  await waitFor(() => evaluate(`document.querySelector(".token-used")?.textContent.includes(${JSON.stringify(String(used))})`), "the tokens used are not shown");
  await setField(".ceiling-input", String(used));
  await press(".composer-budget button", "Set ceiling");
  await waitFor(() => evaluate(`document.querySelector(".token-used")?.textContent.includes("of ${used}")`), "the ceiling is not shown");
  const sends = (await fetched(sendRoute)).length;
  await setField(".chat-input textarea", "over the ceiling");
  await press(".chat-input button", "Send");
  // The composer's own alert, not a stopped turn's stored error above it.
  await waitFor(() => evaluate('/ceiling/.test(document.querySelector(\'.chat-msg.error[role="alert"]\')?.textContent || "")'), "a spent ceiling did not say why nothing was sent");
  assert.equal((await fetched(sendRoute)).length, sends, "a message went out over the ceiling");
  await press(".composer-budget button", "No ceiling");
  await waitFor(() => evaluate('!/ of /.test(document.querySelector(".token-used")?.textContent || " of ")'), "lifting the ceiling did not show");
  await setField(".chat-input textarea", "");

  await evaluate('document.querySelector(".composer-knightlm").click()');
  await waitFor(() => evaluate('document.querySelector(".model-override").value === "knightlm-smolvlm-500m" && document.querySelector(".composer-knightlm").getAttribute("aria-pressed") === "true"'), "the KnightLM shortcut did not choose the model");

  // Play and back: the same conversation is still there.
  const session = await evaluate('localStorage.getItem("rbc.ai.session")');
  const beforePlay = await replies();
  await evaluate('document.querySelector(".composer-play").click()');
  await view("play");
  await open("workbench", "assistant");
  await waitFor(async () => await replies() === beforePlay
    && await evaluate(`localStorage.getItem("rbc.ai.session") === ${JSON.stringify(session)}`), "the conversation did not come back after Play");
  console.log("AI_STREAM_PASS");
}, { width: 1500, height: 1000 })).catch(error => {
  console.error(error);
  console.log("AI_STREAM_FAIL");
  process.exitCode = 1;
});
