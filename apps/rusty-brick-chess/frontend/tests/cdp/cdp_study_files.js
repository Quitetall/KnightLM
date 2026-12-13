// Studies to and from files on the Study page: Export saves the open study as
// <title>.rbcstudy and Export PGN as <title>.pgn; importing the .rbcstudy file
// back under a new title opens a study with the same chapters, boards and
// moves; a PGN file and pasted PGN each become a study, reported by count.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ evaluate, click, setField, view, open }) => {
  const title = "Files study " + Date.now().toString().slice(-6);
  await view("home");
  const study = await evaluate(`(async () => {
    const json = (url, method, body) => fetch(url, {method, headers: {"content-type": "application/json"}, body: body && JSON.stringify(body)}).then(r => r.json());
    const study = await json("/api/studies", "POST", {title: ${JSON.stringify(title)}});
    await json("/api/studies/" + study.id + "/chapters", "POST", {title: "Open game", notes_md: "kept notes"});
    await json("/api/studies/" + study.id + "/chapters", "POST", {title: "Endgame", start_fen: "8/8/8/8/8/8/k7/2K5 w - - 0 1"});
    const chapter = (await json("/api/studies/" + study.id + "/chapters", "GET"))[0];
    const board = await json("/api/boards/" + chapter.primary_board_id, "GET");
    const put = await fetch("/api/boards/" + board.id, {method: "PUT", headers: {"content-type": "application/json"},
      body: JSON.stringify({expected_revision: board.revision, content_json: JSON.stringify({moves: ["e4", "e5"], annotations: [{ply: 0, comment: "a comment"}]})})});
    return put.ok && study.id;
  })()`);
  assert.ok(study, "the study was not seeded");
  // Every download the page starts, by file name.
  await evaluate(`(() => {
    window.saved = {};
    const create = URL.createObjectURL.bind(URL);
    let last;
    URL.createObjectURL = blob => { last = blob.text(); return create(blob); };
    HTMLAnchorElement.prototype.click = function () { const name = this.download; last.then(text => { window.saved[name] = text; }); };
  })()`);
  const saved = name => evaluate(`window.saved[${JSON.stringify(name)}] ?? null`);
  const studies = () => evaluate('fetch("/api/studies").then(r => r.json())');
  const selectedRow = () => evaluate('document.querySelector(".study-row.selected .study-row-title")?.textContent.trim()');
  const report = () => evaluate('document.querySelector(".study-import-result")?.textContent.trim()');
  // Picks `text` as a file named `name` in the import panel's file input.
  const pick = (name, text) => evaluate(`(() => {
    const input = document.querySelector(".study-import-input");
    const transfer = new DataTransfer();
    transfer.items.add(new File([${JSON.stringify(text)}], ${JSON.stringify(name)}, {type: "text/plain"}));
    input.files = transfer.files;
    input.dispatchEvent(new Event("change", {bubbles: true}));
    return true;
  })()`);

  await open("train", "study");
  await waitFor(() => evaluate(`(() => {
    const row = [...document.querySelectorAll(".study-row")].find(row => row.textContent.includes(${JSON.stringify(title)}));
    row?.click();
    return !!row;
  })()`), "the study is not listed");
  await waitFor(() => evaluate('!!document.querySelector(".study-export")'), "the study did not open");

  await click(".study-export");
  await waitFor(async () => (await saved(title + ".rbcstudy")) !== null, "Export did not save " + title + ".rbcstudy");
  const bundle = JSON.parse(await saved(title + ".rbcstudy"));
  assert.equal(bundle.title, title);
  assert.equal(bundle.chapters.length, 2, "the bundle does not hold both chapters");
  await click(".study-export-pgn");
  await waitFor(async () => (await saved(title + ".pgn")) !== null, "Export PGN did not save " + title + ".pgn");
  const pgn = await saved(title + ".pgn");
  assert.ok(pgn.includes("a comment") && /1\. e4\b/.test(pgn) && pgn.includes("[ChapterName \"Endgame\"]"), "the PGN lacks the moves, comment or chapters");

  // The .rbcstudy file back in, under another title.
  await click(".study-import summary");
  await setField(".study-import-title", title + " (imported)");
  await pick(title + ".rbcstudy", JSON.stringify(bundle));
  await waitFor(async () => /chapters: 2, boards: 2/.test(await report() || ""), "the import was not reported");
  await waitFor(async () => (await selectedRow()) === title + " (imported)", "the imported study did not open");
  const imported = (await studies()).find(s => s.title === title + " (imported)");
  const chapters = await evaluate(`fetch("/api/studies/${imported.id}/chapters").then(r => r.json())`);
  assert.deepEqual(chapters.map(c => c.title), ["Open game", "Endgame"]);
  assert.equal(chapters[0].notes_md, "kept notes");
  const board = await evaluate(`fetch("/api/boards/${chapters[0].primary_board_id}").then(r => r.json())`);
  const content = JSON.parse(board.content_json);
  assert.deepEqual(content.moves, ["e4", "e5"]);
  assert.equal(content.annotations[0].comment, "a comment");
  await waitFor(() => evaluate('[...document.querySelectorAll(".move-tree .move-san")].map(m => m.textContent.trim()).filter(Boolean).join(" ") === "e4 e5"'), "the imported study's moves are not shown");

  // A PGN file: one chapter per game, named after the file's study.
  const lichess = `[Event "Ruy: Main"]\n[StudyName "Ruy ${title}"]\n[ChapterName "Main"]\n\n1. e4 e5 2. Nf3 Nc6 (2... d6) 3. Bb5 *\n\n[Event "Ruy: Sideline"]\n[StudyName "Ruy ${title}"]\n[ChapterName "Sideline"]\n\n1. e4 c5 *\n`;
  await pick("ruy.pgn", lichess);
  await waitFor(async () => /chapters: 2, boards: 3/.test(await report() || ""), "the PGN file import was not reported");
  await waitFor(async () => (await selectedRow()) === "Ruy " + title, "the PGN study did not open");

  // Pasted PGN, with a title.
  await setField(".study-import-title", title + " pasted");
  await setField(".study-import-pgn", "1. d4 d5 2. c4 *");
  await click(".study-import-paste");
  await waitFor(async () => /chapters: 1, boards: 1/.test(await report() || ""), "the pasted import was not reported");
  await waitFor(async () => (await selectedRow()) === title + " pasted", "the pasted study did not open");

  // A broken bundle is refused with a message, and nothing opens.
  const before = (await studies()).length;
  await pick("broken.rbcstudy", "{not json");
  await waitFor(async () => /not a readable/.test(await report() || ""), "a broken bundle was not refused");
  assert.equal((await studies()).length, before, "a broken bundle made a study");
  console.log("RBC_STUDY_FILES_PASS");
}, { width: 1600, height: 1000 }).catch(error => {
  console.error(error);
  console.log("RBC_STUDY_FILES_FAIL");
  process.exitCode = 1;
});
