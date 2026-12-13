// The board's paste box reads every notation the notation crate detects, and
// "Copy as" writes the line or position in each format the crate writes.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ base, command, evaluate, click, clickText, setField, view, open }) => {
  await view("home");
  await open("workbench", "analysis");
  await click('[data-analysis-view="detailed"]');
  const board = ".recorded-board";
  const fen = () => evaluate(`document.querySelector("${board} .fen-line code")?.textContent || ""`);
  const status = () => evaluate(`document.querySelector("${board} aside .status")?.textContent || ""`);
  const paste = async text => {
    if (!await evaluate(`!!document.querySelector("${board} .pgn-box")`)) await clickText(board + " button", "Paste PGN…");
    await setField(board + " .pgn-box textarea", text);
    await clickText(board + " .pgn-box button", "Load PGN");
  };
  const afterE4E5 = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";

  await paste("e2e4 e7e5");
  await waitFor(async () => (await fen()) === afterE4E5, "a UCI move list did not load");
  await clickText(board + " .controls button", "Reset");
  await paste("position startpos moves e2e4 e7e5 g1f3");
  await waitFor(async () => (await fen()).includes("/5N2/") && (await fen()).includes(" b "), "a UCI position command did not load");
  await paste("bbrqnnkr/pppppppp/8/8/8/8/PPPPPPPP/BBRQNNKR w HCh - 0 1");
  await waitFor(async () => (await fen()).startsWith("bbrqnnkr/pppppppp/8/8/8/8/PPPPPPPP/BBRQNNKR w "), "a Shredder-FEN did not load");
  await paste('rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - bm e5; id "epd fixture";');
  await waitFor(async () => (await fen()).startsWith("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq -"), "an EPD did not load");
  // One operation gives an EPD the six fields of a FEN; both boxes still read it.
  await paste("rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - bm Nf3;");
  await waitFor(async () => (await fen()).startsWith("rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq -"), "a one-operation EPD did not paste");
  await setField(board + " .load input", "rnbqkbnr/pppppppp/8/8/3P4/8/PPP1PPPP/RNBQKBNR b KQkq - bm d5;");
  await click(board + " .load button");
  await waitFor(async () => (await fen()).startsWith("rnbqkbnr/pppppppp/8/8/3P4/8/PPP1PPPP/RNBQKBNR b KQkq -"), "a one-operation EPD did not load in the FEN box");

  // A move that does not play is named by its ply, and the board stays.
  const before = await fen();
  await paste("e2e4 e7e5 e1e3");
  await waitFor(async () => /UCI moves/.test(await status()) && /ply 3/.test(await status()), "the refused paste does not say where: " + await status());
  assert.equal(await fen(), before, "a refused paste changed the board");

  await paste("e2e4 e7e5 g1f3 b8c6 f1c4 g8f6 e1g1");
  await waitFor(async () => (await fen()).includes("/RNBQ1RK1 b "), "the castling line did not load");
  await command("Browser.grantPermissions", {origin:new URL(base).origin, permissions:["clipboardReadWrite", "clipboardSanitizedWrite"]});
  const copied = async (format, expected) => {
    await setField(board + " .export-row select", format, "change");
    await clickText(board + " .export-row button", "Copy");
    await waitFor(async () => {
      const text = await evaluate("navigator.clipboard.readText()");
      return typeof expected === "string" ? text === expected : expected.test(text);
    }, "Copy as " + format + " did not copy " + expected);
    assert.match(await status(), /^Copied as /);
  };
  await copied("uci", "e2e4 e7e5 g1f3 b8c6 f1c4 g8f6 e1g1");
  await copied("uci960", "e2e4 e7e5 g1f3 b8c6 f1c4 g8f6 e1h1");
  await copied("san", "e4 e5 Nf3 Nc6 Bc4 Nf6 O-O");
  await copied("epd", "r1bqkb1r/pppp1ppp/2n2n2/4p3/2B1P3/5N2/PPPP1PPP/RNBQ1RK1 b kq -");
  await copied("shredder", / b ha - /);
  await copied("position", /^position .* moves e2e4 e7e5 g1f3 b8c6 f1c4 g8f6 e1g1$/);
  await copied("pgn", /4\. O-O \*/);
  console.log("RBC_NOTATION_FORMATS_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_NOTATION_FORMATS_FAIL");
  process.exitCode = 1;
});
