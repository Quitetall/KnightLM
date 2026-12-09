// Text mode: turned on in Settings, the Analysis page gains a text board with a
// skip link to it. Questions about the position are answered in a live log, a
// typed move is played on the board, a move made on the drawn board is read
// out, nonsense is refused with a way forward, and the command bar turns it off.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, destination, view, screenshot }) => {
  await view("home");
  assert.ok(!await evaluate('!!document.querySelector(".text-mode")'), "text mode is on before you chose it");
  await destination("settings");
  await view("settings");
  await evaluate('document.querySelector(".text-mode-toggle input").click(); true');
  await waitFor(() => evaluate('localStorage.getItem("rbc.text_mode") === "1"'), "the choice was not kept");

  await destination("workbench");
  await view("workbench");
  await click('[data-open-view="analysis"]');
  await view("analysis");
  await waitFor(() => evaluate('!!document.querySelector(".text-mode #text-move")'), "no text board on Analysis");
  assert.ok(await evaluate('[...document.querySelectorAll(".skip-link")].some(a => a.getAttribute("href") === "#text-move")'), "no skip link to the text board");
  assert.equal(await evaluate('document.querySelector(".text-log").getAttribute("aria-live")'), "polite");

  const log = () => evaluate('[...document.querySelectorAll(".text-log li")].map(li => li.textContent).join("\\n")');
  const ask = async text => {
    const before = await evaluate('document.querySelectorAll(".text-log li").length');
    await evaluate(`(() => {
      const input = document.querySelector("#text-move");
      input.value = ${JSON.stringify(text)};
      input.dispatchEvent(new Event("input", {bubbles: true}));
      input.form.requestSubmit();
      return true;
    })()`);
    await waitFor(() => evaluate(`document.querySelectorAll(".text-log li").length > ${before}`), `no answer to ${text}`);
    await new Promise(resolve => setTimeout(resolve, 150));
  };

  await ask("pieces");
  assert.match(await log(), /White: King e1, Queen d1, Rook a1, Rook h1/);
  assert.match(await log(), /Black: King e8/);
  await ask("e4");
  assert.match(await log(), /e4 empty/);
  await ask("legal");
  assert.match(await log(), /20 legal moves: .*Nf3/);

  await ask("e2e4");
  await waitFor(() => evaluate('!!document.querySelector(\'.recorded-board [data-square="e4"] svg\')'), "the typed move was not played");
  await waitFor(async () => /e4\. Black to move\./.test(await log()), "the typed move was not read out");
  await ask("scan e");
  assert.match(await log(), /e-file: e1 white king, e4 white pawn, e7 black pawn, e8 black king/);
  await ask("Qh5 please");
  assert.match(await log(), /Qh5 please is not a legal move or a question\. Type help/);

  // A move on the drawn board is read out too.
  const sq = name => evaluate(`(() => { const r = document.querySelector('.recorded-board [data-square="${name}"]').getBoundingClientRect(); return {x: r.left + r.width / 2, y: r.top + r.height / 2}; })()`);
  for (const name of ["c7", "c5"]) {
    const p = await sq(name);
    for (const type of ["mousePressed", "mouseReleased"]) await command("Input.dispatchMouseEvent", { type, ...p, button: "left", clickCount: 1 });
  }
  await waitFor(async () => /c5\. White to move\./.test(await log()), "a board move was not read out");
  await ask("moves");
  assert.match(await log(), /1\. e4 c5/);
  await screenshot("text-mode");

  // The command bar turns it off.
  await evaluate('document.dispatchEvent(new KeyboardEvent("keydown", {key: "k", ctrlKey: true, bubbles: true})); true');
  await waitFor(() => evaluate('!!document.querySelector(".palette input, .command-bar input, [role=dialog] input")'), "the command bar did not open");
  await evaluate(`(() => {
    const input = document.querySelector(".palette input, .command-bar input, [role=dialog] input");
    input.value = "Text mode: off";
    input.dispatchEvent(new Event("input", {bubbles: true}));
    return true;
  })()`);
  await new Promise(resolve => setTimeout(resolve, 200));
  await evaluate('document.querySelector(".palette input, .command-bar input, [role=dialog] input").dispatchEvent(new KeyboardEvent("keydown", {key: "Enter", bubbles: true})); true');
  await waitFor(() => evaluate('!document.querySelector(".text-mode") && localStorage.getItem("rbc.text_mode") === "0"'), "the command bar did not turn text mode off");
  console.log("RBC_TEXT_MODE_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_TEXT_MODE_FAIL");
  process.exitCode = 1;
});
