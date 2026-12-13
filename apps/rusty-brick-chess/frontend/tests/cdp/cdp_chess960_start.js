// Chess960 from Analysis: a start chosen by number opens as a new line, ready
// to play, with castling king onto rook, and saves with its variant and start.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ evaluate, click, setField, view, open, clickSquare }) => {
  await view("home");
  await open("workbench", "analysis");
  await click('[data-analysis-view="detailed"]');
  const board = ".recorded-board";
  const fen = () => evaluate(`document.querySelector("${board} .fen-line code")?.textContent || ""`);
  const tabs = () => evaluate('document.querySelectorAll(".ws-tab").length');
  const before = await tabs();

  await setField(".c960-number", "400", "change");
  await click(".c960-start");
  await waitFor(async () => (await fen()).startsWith("bbrqnnkr/pppppppp/8/8/8/8/PPPPPPPP/BBRQNNKR w "), "Chess960 #400 is not on the board");
  await waitFor(async () => (await tabs()) > before || await evaluate('document.querySelector(".ws-tab.active")?.textContent.includes("Chess960 #400")'), "the start did not open as its own line");
  assert.match(await evaluate('document.querySelector(".ws-tab.active")?.textContent || ""'), /Chess960 #400/);

  const play = async (from, to) => {
    await clickSquare(`${board} .board`, from);
    await clickSquare(`${board} .board`, to);
  };
  await play("f1", "g3");
  await waitFor(async () => (await fen()).includes(" b "), "Ng3 was not played");
  await play("f8", "g6");
  await waitFor(async () => (await fen()).includes("/6N1/") && (await fen()).includes(" w "), "Ng6 was not played");
  // Castling in Chess960: the king moves onto its rook.
  await play("g1", "h1");
  await waitFor(async () => (await fen()).includes("/BBRQNRK1 b "), "the king did not castle: " + await fen());

  await click('[data-analysis-view="detailed"]');
  await evaluate(`(() => {
    window.savedFiles = [];
    HTMLAnchorElement.prototype.click = function () {
      fetch(this.href).then(response => response.text()).then(text => window.savedFiles.push(text));
    };
  })()`);
  await click(".detailed-analysis .save-line-pgn");
  await waitFor(() => evaluate("window.savedFiles.length === 1"), "Save PGN downloaded nothing");
  const pgn = await evaluate("window.savedFiles[0]");
  assert.ok(pgn.includes('[Variant "Chess960"]') && pgn.includes('[FEN "bbrqnnkr/'), "the saved line lacks its variant or start: " + pgn);
  assert.match(pgn, /1\. Ng3 Ng6 2\. O-O/);
  console.log("RBC_CHESS960_START_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_CHESS960_START_FAIL");
  process.exitCode = 1;
});
