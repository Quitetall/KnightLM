// The assistant composer: slash palette, @-mentions as chips, attachments,
// temperature and model, and regenerate. Each is checked by what a person would
// see happen.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, press, setField, view, open, watchFetch, fetched }) => {
  const draft = () => evaluate('document.querySelector(".composer").value');
  const chips = kind => evaluate(`[...document.querySelectorAll(".context-chip")].filter(chip => ${JSON.stringify(kind ?? null)} === null || chip.dataset.kind === ${JSON.stringify(kind ?? null)}).length`);
  // Typed the way a person types, so the composer sees real input.
  const type = async text => {
    await setField(".composer", "");
    await evaluate('document.querySelector(".composer").focus()');
    await command("Input.insertText", { text });
    await waitFor(async () => await draft() === text, "the composer did not take the typed text");
  };

  // Something to mention: a study and its board.
  await view("home");
  assert.ok(await evaluate(`(async () => {
    const study = await (await fetch("/api/studies", {method: "POST", headers: {"content-type": "application/json"}, body: JSON.stringify({title: "Composer study"})})).json();
    await fetch("/api/studies/" + study.id + "/chapters", {method: "POST", headers: {"content-type": "application/json"}, body: JSON.stringify({title: "A chapter"})});
    return Boolean(study.id);
  })()`), "the study to mention was not created");

  // A conversation created the way a person does it, so the composer is enabled.
  await open("workbench", "assistant");
  await press("button", "New chat");
  await waitFor(() => evaluate('!!document.querySelector(".composer") && !!localStorage.getItem("rbc.ai.session")'), "New chat did not open a composer");

  // Slash palette: "/" lists commands, and picking one fills the draft.
  await evaluate('(() => { const t = document.querySelector(".composer"); t.focus(); t.value = "/"; t.dispatchEvent(new Event("input", {bubbles: true})); })()');
  await waitFor(() => evaluate('document.querySelectorAll(".composer-palette.slash .item").length >= 3'), "the slash palette lists too few commands");
  await click(".composer-palette.slash .item");
  await waitFor(async () => (await draft()).length > 20 && await evaluate('!document.querySelector(".composer-palette")'), "picking a command did not fill the draft and close the palette");

  // @-mention: "@" lists references, and picking one adds a chip that can be removed.
  await setField(".composer", "look at @");
  await waitFor(() => evaluate('document.querySelectorAll(".composer-palette.mention .item").length >= 1'), "@ listed nothing to mention");
  await click(".composer-palette.mention .item");
  await waitFor(async () => await chips() === 1, "picking a mention did not add one chip");
  await click(".chip-remove");
  await waitFor(async () => await chips() === 0, "removing the chip did not remove it");

  // Attachments: a FEN typed into the composer becomes the position chip, and a
  // pasted game becomes a game chip and leaves the draft empty.
  await type("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1");
  await click(".attach-fen");
  await waitFor(async () => await chips("fen") === 1, "the typed FEN was not attached");
  await type('[Event "x"] 1. e4 e5');
  await click(".attach-pgn");
  await waitFor(async () => await chips("pgn") === 1 && await draft() === "", "the pasted game was not attached");
  assert.ok(await evaluate('!!document.querySelector(".attach-image") && !!document.querySelector(".model-override")'), "the image attachment or the model field is missing");

  // Temperature, model and the attachments reach the request.
  const sendRoute = "/api/ai/sessions/{id}/send";
  await watchFetch(sendRoute);
  await setField(".temperature", "0.9");
  await waitFor(() => evaluate('document.querySelector(".temperature-value")?.textContent.trim() === "0.9"'), "the temperature label did not follow the slider");
  await setField(".model-override", "extra-model");
  await setField(".composer", "hello there");
  await waitFor(() => evaluate('document.querySelector(".composer-send")?.disabled === false'), "Send is not enabled");
  await click(".composer-send");
  await waitFor(async () => (await fetched(sendRoute)).length > 0, "nothing was sent");
  const [{ request }] = await fetched(sendRoute);
  const body = JSON.stringify(request);
  assert.ok(body.includes('"temperature":0.9') && body.includes('"model":"extra-model"') && body.includes("Context:"),
    "the request lacks the temperature, the model or the attachments: " + body.slice(0, 300));
  await waitFor(() => evaluate('!!document.querySelector(".composer-regenerate")'), "there is no Regenerate after a reply");
  console.log("AI_COMPOSER_PASS");
}, { width: 1500, height: 1000 }).catch(error => {
  console.error(error);
  console.log("AI_COMPOSER_FAIL");
  process.exitCode = 1;
});
