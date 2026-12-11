// The Study tab's boards, notes and publishing: add a board and mark one
// primary, write notes that render as markdown, show a board's moves and
// annotations, switch boards, publish (read-only in the UI and refused by the
// API), and open a study position in Analysis. Creating, ordering, tagging and
// ticking chapters is cdp_study_authoring's.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, setField, view, open }) => {
  // The title tells this run's study apart in a database that holds others.
  const title = "Board study " + Date.now().toString().slice(-6);
  await view("home");
  const study = await evaluate(`(async () => {
    const post = (path, body) => fetch(path, {method: "POST", headers: {"content-type": "application/json"}, body: JSON.stringify(body)}).then(r => r.json());
    const study = await post("/api/studies", {title: ${JSON.stringify(title)}});
    await post("/api/studies/" + study.id + "/chapters", {title: "Openings"});
    return study.id;
  })()`);
  assert.ok(study, "the study was not created");
  const boards = () => evaluate('document.querySelectorAll(".strip-board").length');
  const selected = () => evaluate('document.querySelector(".strip-board.selected")?.textContent.trim()');

  await open("train", "study");
  await waitFor(() => evaluate(`(() => {
    const row = [...document.querySelectorAll(".study-row")].find(row => row.textContent.includes(${JSON.stringify(title)}));
    row?.click();
    return !!row;
  })()`), "the study is not listed");
  await waitFor(async () => await boards() >= 1, "the chapter's boards are not shown");
  const before = await boards();
  await click(".strip-add");
  await waitFor(async () => await boards() === before + 1, "adding a board did not add one");
  await click(".strip-primary");
  await waitFor(() => evaluate('[...document.querySelectorAll(".strip-board")].some(board => board.textContent.includes("★"))'), "no board is marked primary");

  // Notes render as markdown in the preview.
  await setField(".notes-editor", "## Notes for the chapter\n\n- first point\n- second **bold** point");
  await click(".notes-save");
  await click(".notes-preview-toggle");
  await waitFor(() => evaluate(`document.querySelectorAll(".notes-preview h2").length === 1
    && document.querySelectorAll(".notes-preview li").length === 2
    && document.querySelectorAll(".notes-preview b").length === 1`), "the notes preview did not render the markdown");
  await click(".notes-preview-toggle");

  // Two moves, an arrow, a circle and a comment on every board of the chapter,
  // through the API the editor uses; which board the strip shows is the UI's business.
  assert.ok(await evaluate(`(async () => {
    const chapter = (await (await fetch("/api/studies/" + ${JSON.stringify(study)} + "/chapters")).json())[0];
    const ids = JSON.parse(chapter.board_ids_json || "[]");
    const content = JSON.stringify({moves: ["e4", "e5"], arrows: [{from: "e2", to: "e4"}], circles: [{square: "e5"}],
      annotations: [{ply: 0, comment: "a note on the first move"}]});
    let ok = ids.length > 0;
    for (const id of ids) {
      const current = await (await fetch("/api/boards/" + id)).json();
      const put = await fetch("/api/boards/" + id, {method: "PUT", headers: {"content-type": "application/json"},
        body: JSON.stringify({expected_revision: current.revision, content_json: content})});
      ok = ok && put.ok;
    }
    return ok;
  })()`), "the chapter's boards were not seeded");
  // Choosing the chapter again picks up the new revision.
  await click(".chapter-row");
  await waitFor(async () => await evaluate('[...document.querySelectorAll(".move-san")].map(move => move.textContent.trim()).filter(Boolean).join(" ")') === "e4 e5"
    && await evaluate('document.querySelectorAll(".annotation-row").length === 1'), "the board's moves and comment did not show");

  const first = await selected();
  await click(".strip-board:not(.selected)");
  await waitFor(async () => await selected() !== first, "choosing another board did not select it");
  await waitFor(() => evaluate('document.querySelectorAll(".move-tree .move-san").length >= 2'), "the chosen board's moves did not load");

  await click(".study-publish");
  await waitFor(() => evaluate('document.querySelector(".study-lifecycle")?.textContent.trim() === "published" && document.querySelector(".chapter-add")?.disabled === true'), "the published study did not become read-only");
  const record = await evaluate(`fetch("/api/studies").then(r => r.json()).then(rows => rows.find(row => row.id === ${JSON.stringify(study)}))`);
  assert.ok(record?.current_version >= 1, "publishing did not record a version");
  assert.ok(await evaluate(`fetch("/api/studies/" + ${JSON.stringify(study)} + "/chapters", {method: "POST", headers: {"content-type": "application/json"},
    body: JSON.stringify({title: "Rejected change"})}).then(r => !r.ok)`), "the API still accepts a change to the published study");

  // A study board opens as a workspace of its own, at the position on screen.
  await click(".move-tree .move-san");
  await waitFor(() => evaluate('document.querySelector(".study-board-slot .fen-line code")?.textContent.includes(" b ")'), "choosing 1. e4 did not show its position");
  const fen = await evaluate('document.querySelector(".study-board-slot .fen-line code").textContent');
  await click(".board-open");
  const inAnalysis = `document.querySelector("main")?.dataset.view === "analysis" && document.querySelector(".recorded-board .fen-line code")?.textContent === ${JSON.stringify(fen)}`;
  await waitFor(() => evaluate(inAnalysis), "Analysis did not open at the study position");
  await command("Page.reload");
  await waitFor(() => evaluate(`performance.getEntriesByType("navigation")[0]?.type === "reload" && ${inAnalysis}`), "Analysis did not restore the study position after a reload");
  console.log("AI_STUDY_PASS");
}, { width: 1600, height: 1000 }).catch(error => {
  console.error(error);
  console.log("AI_STUDY_FAIL");
  process.exitCode = 1;
});
