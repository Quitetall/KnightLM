// Study in the UI v2 layout: moves played on the board are saved with it, and
// a move played earlier in the line replaces the rest once confirmed; a
// comment and a mark on a move are saved into the board's annotations; an
// arrow drawn on a position is saved with that position and comes back with
// it; guess-the-move takes back a wrong move, accepts the study's move,
// answers for the other side, and keeps the chapter's score at the end; a
// published study's board refuses a move and offers Copy; the page fits
// three window sizes.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, setField, view, open, clickSquare, drag, screenshot }) => {
  await view("home");
  const seeded = await evaluate(`(async () => {
    const json = (url, method, body) => fetch(url, {method, headers: {"content-type": "application/json"}, body: body && JSON.stringify(body)}).then(r => r.json());
    const study = await json("/api/studies", "POST", {title: "Ruy study", description_md: ""});
    await json("/api/studies/" + study.id + "/chapters", "POST", {title: "Main line", start_fen: ""});
    const chapter = (await json("/api/studies/" + study.id + "/chapters", "GET"))[0];
    const boardId = JSON.parse(chapter.board_ids_json || "[]")[0] || chapter.primary_board_id;
    return {study: study.id, chapter: chapter.id, board: boardId};
  })()`);
  assert.ok(seeded, "the study was not seeded");
  const content = () => evaluate(`fetch("/api/boards/${seeded.board}").then(r => r.json()).then(b => JSON.parse(b.content_json || "{}"))`);
  const tree = () => evaluate('[...document.querySelectorAll(".move-tree .move-san")].map(m => m.textContent.trim()).filter(Boolean).join(" ")');
  const play = async (scope, a, b) => {
    for (const name of [a, b]) await clickSquare(scope, name);
  };

  await open("train", "study");
  await waitFor(() => evaluate('[...document.querySelectorAll(".study-row")].some(r => r.textContent.includes("Ruy study"))'), "the study is not listed");
  await evaluate('[...document.querySelectorAll(".study-row")].find(r => r.textContent.includes("Ruy study")).click(); true');
  await waitFor(() => evaluate('!!document.querySelector(\'.study-board-slot [data-square="e2"]\')'), "the chapter's board did not load");

  // The line is played on the board, move by move, and saved with it.
  for (const [a, b] of [["e2", "e4"], ["e7", "e5"], ["g1", "f3"], ["b8", "c6"]]) {
    const before = (await content()).moves?.length || 0;
    await play(".study-board-slot", a, b);
    await waitFor(async () => ((await content()).moves?.length || 0) === before + 1, `the move ${a}${b} was not saved`);
  }
  assert.deepEqual((await content()).moves, ["e4", "e5", "Nf3", "Nc6"]);
  await waitFor(async () => (await tree()) === "e4 e5 Nf3 Nc6", "the move list does not show the played line");

  // A move after 2. Nf3 replaces 2... Nc6, once confirmed.
  await click('.move-san[data-move-index="2"]');
  await evaluate("window.confirm = () => false");
  await play(".study-board-slot", "f8", "c5");
  await new Promise(resolve => setTimeout(resolve, 400));
  assert.deepEqual((await content()).moves, ["e4", "e5", "Nf3", "Nc6"], "a declined replacement changed the line");
  await waitFor(async () => (await tree()) === "e4 e5 Nf3 Nc6", "a declined replacement was not put back");
  await click('.move-san[data-move-index="2"]');
  await evaluate("window.confirm = () => true");
  await play(".study-board-slot", "f8", "c5");
  await waitFor(async () => JSON.stringify((await content()).moves) === JSON.stringify(["e4", "e5", "Nf3", "Bc5"]), "the confirmed replacement was not saved");
  await waitFor(async () => (await tree()) === "e4 e5 Nf3 Bc5", "the move list does not show the new line");
  await click('.move-san[data-move-index="2"]');
  await evaluate("window.confirm = () => true");
  await play(".study-board-slot", "b8", "c6");
  await waitFor(async () => JSON.stringify((await content()).moves) === JSON.stringify(["e4", "e5", "Nf3", "Nc6"]), "the line was not played back");
  await waitFor(() => evaluate('document.querySelectorAll(".move-tree .move-san").length === 4'), "the chapter's moves did not load");
  await waitFor(() => evaluate('!!document.querySelector(".move-note")'), "the move editor is missing");

  // A comment and a mark on 1. e4.
  await click('.move-san[data-move-index="0"]');
  await waitFor(() => evaluate('document.querySelector(".move-note")?.dataset.moveIndex === "0"'), "the editor did not follow the move");
  assert.match(await evaluate('document.querySelector(".move-note-label").textContent'), /Comment on 1\. e4/);
  await setField(".move-comment", "Best by test.", "change");
  await click('.move-glyphs [data-nag="!"]');
  await waitFor(async () => {
    const c = await content();
    return (c.annotations || []).some(a => a.ply === 0 && a.comment === "Best by test." && a.nag === "!");
  }, "the comment and mark were not saved");
  await waitFor(() => evaluate('document.querySelector(\'.move-san[data-move-index="0"] + .move-glyph\')?.textContent === "!"'), "the mark is not shown in the moves");
  assert.equal(await evaluate('document.querySelectorAll(".annotation-row").length'), 1, "the comment is not listed");
  // Pressing the mark again takes it off and keeps the comment.
  await click('.move-glyphs [data-nag="!"]');
  await waitFor(async () => {
    const a = ((await content()).annotations || []).find(a => a.ply === 0);
    return a && !a.nag && a.comment === "Best by test.";
  }, "taking the mark off lost the comment or kept the mark");

  // An arrow drawn after 1. e4 is saved with that position.
  await drag(".study-board-slot", "g8", "f6", { button: "right" });
  await waitFor(async () => ((await content()).ply_shapes || {})["1"]?.length === 1, "the arrow was not saved with the position");
  const arrows = () => evaluate('document.querySelectorAll(".study-board-slot .shapes line").length');
  await click('.move-san[data-move-index="2"]');
  await waitFor(async () => (await arrows()) === 0, "the arrow showed on another position");
  await click('.move-san[data-move-index="0"]');
  await waitFor(async () => (await arrows()) === 1, "the arrow did not come back with its position");
  await screenshot("study-notes");

  // Guess the move, as White.
  await click(".study-practise");
  const guess = () => evaluate('document.querySelector(".study-practice-pane")?.dataset.guess');
  await waitFor(async () => (await guess()) === "waiting", "practice did not start");
  const guessMove = (a, b) => play(".study-practice-pane", a, b);
  const piece = name => evaluate(`!!document.querySelector('.study-practice-pane [data-square="${name}"] svg')`);
  await guessMove("d2", "d4");
  await waitFor(async () => (await guess()) === "wrong", "a wrong move was accepted");
  await waitFor(async () => (await piece("d2")) && !(await piece("d4")), "the wrong move was not taken back");
  await guessMove("e2", "e4");
  await waitFor(async () => (await guess()) === "waiting" && (await piece("e5")), "the study move was not accepted, or Black did not reply");
  assert.match(await evaluate('document.querySelector(".practice-feedback").textContent'), /Yes: e4\. Best by test\./, "the move's comment is not shown");
  await guessMove("g1", "f3");
  await waitFor(async () => (await guess()) === "done", "the line did not finish");
  assert.match(await evaluate('document.querySelector(".practice-feedback").textContent'), /1 of 2 found first time/);
  await waitFor(() => evaluate('[...document.querySelectorAll(".chapter-row")].some(r => r.textContent.includes("Main line") && r.querySelector(".chapter-done input")?.checked)'), "the chapter was not ticked");
  await waitFor(() => evaluate('[...document.querySelectorAll(".chapter-row")].find(r => r.textContent.includes("Main line"))?.querySelector(".chapter-score")?.textContent.trim() === "50%"'), "the chapter does not show its practice score");
  const progress = await evaluate(`fetch("/api/studies/${seeded.study}/progress?user=you").then(r => r.json())`);
  assert.ok(progress.some(row => row.board_id === seeded.board && row.attempts === 1 && row.score === 0.5), "the practice run was not recorded: " + JSON.stringify(progress));
  await screenshot("study-practice");
  await click(".study-practise");
  await waitFor(() => evaluate('!document.querySelector(".study-practice-pane") && !!document.querySelector(".move-note")'), "Back to editing did not return");

  // A published study's board takes no move: the line comes back, and Copy is offered.
  await click(".study-publish");
  await waitFor(() => evaluate('document.querySelector(".chapter-add")?.disabled === true'), "the study did not publish");
  await waitFor(() => evaluate('!!document.querySelector(\'.study-board-slot [data-square="d2"]\')'), "the board did not come back after publishing");
  // The board keeps the position last picked in the moves (after 1. e4, Black
  // to move): go to the end of the line, where White's d4 is a legal move.
  await click('.move-san[data-move-index="3"]');
  await waitFor(() => evaluate('document.querySelector(".study-board-slot .fen-line code")?.textContent.includes(" w ")'), "the board did not go to the end of the line");
  await play(".study-board-slot", "d2", "d4");
  await waitFor(() => evaluate('!!document.querySelector(".study-refusal .study-refusal-copy")'), "the refused move offered no Copy");
  assert.deepEqual((await content()).moves, ["e4", "e5", "Nf3", "Nc6"], "the published board took a move");
  await waitFor(async () => (await tree()) === "e4 e5 Nf3 Nc6", "the refused move stayed in the list");

  for (const [width, height] of [[900, 600], [1280, 720], [1920, 1080]]) {
    await command("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
    await new Promise(resolve => setTimeout(resolve, 300));
    const fit = await evaluate(`(() => {
      const b = document.querySelector(".study-board-slot .board").getBoundingClientRect();
      return { overflow: document.documentElement.scrollWidth - innerWidth, right: b.right, width: b.width };
    })()`);
    if (fit.overflow > 0 || fit.right > width || fit.width < 200) throw new Error(`layout at ${width}x${height}: ${JSON.stringify(fit)}`);
    await screenshot(`study-${width}x${height}`);
  }
  // A narrow window stacks the study, so the board gets the width rather than a 250px column.
  await command("Emulation.setDeviceMetricsOverride", { width: 800, height: 900, deviceScaleFactor: 1, mobile: false });
  await waitFor(() => evaluate(`(() => {
    const board = document.querySelector(".study-board-slot .board");
    board.scrollIntoView({block: "center"});
    const r = board.getBoundingClientRect();
    return r.width > 400 && r.top >= 0 && r.bottom <= innerHeight
      && board.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));
  })()`), "at 800x900 the study board is squeezed or out of reach");
  console.log("RBC_STUDY_V2_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_STUDY_V2_FAIL");
  process.exitCode = 1;
});
