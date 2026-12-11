// Compare: pick two studies, see the scope chip, read and filter the diff rows,
// step both boards, export, see a completed chapter's badge, hand the
// comparison to the Assistant, and clear it.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ evaluate, click, clickText, view, open }) => {
  // One chapter each with different moves, so the first diff row has two real
  // positions and the ply control has somewhere to go. The titles carry a
  // timestamp because a run may add to a database that holds earlier pairs.
  const stamp = Date.now().toString().slice(-6);
  const left = "Left " + stamp;
  const right = "Right " + stamp;
  const scope = () => evaluate('fetch("/api/compare/scope").then(r => r.json())');
  const plyLabel = () => evaluate('document.querySelector(".ply-label")?.textContent.trim() || ""');
  await view("home");
  assert.ok(await evaluate(`(async () => {
    const post = async (path, body) => (await fetch(path, {method: "POST", headers: {"content-type": "application/json"}, body: JSON.stringify(body)})).json();
    const seed = async (title, moves) => {
      const study = await post("/api/studies", {title});
      const chapter = await post("/api/studies/" + study.id + "/chapters", {title: "Openings"});
      const board = await (await fetch("/api/boards/" + chapter.board.id)).json();
      const put = await fetch("/api/boards/" + chapter.board.id, {method: "PUT", headers: {"content-type": "application/json"},
        body: JSON.stringify({expected_revision: board.revision, content_json: JSON.stringify({moves, arrows: [], circles: [], notes_md: ""})})});
      return put.ok;
    };
    return await seed(${JSON.stringify(left)}, ["e4", "e5"]) && await seed(${JSON.stringify(right)}, ["e4", "e5", "Nf3"]);
  })()`), "the studies were not seeded");

  await open("workbench", "compare");
  await waitFor(() => evaluate(`(() => {
    const rows = [...document.querySelectorAll(".compare-row")];
    const find = title => rows.find(row => row.querySelector(".compare-title").textContent.trim() === title);
    const leftRow = find(${JSON.stringify(left)}), rightRow = find(${JSON.stringify(right)});
    if (!leftRow || !rightRow) return false;
    leftRow.querySelector(".pick-left").click();
    rightRow.querySelector(".pick-right").click();
    return true;
  })()`), "the seeded studies are not listed");
  await click(".compare-run");
  await waitFor(() => evaluate(`(() => {
    const chip = document.querySelector(".scope-chip")?.textContent || "";
    return chip.includes(${JSON.stringify(left)}) && chip.includes(${JSON.stringify(right)}) && document.querySelectorAll(".diff-row").length >= 1;
  })()`), "the comparison did not show its scope and rows");
  await waitFor(async () => (await scope()).active === true, "the comparison scope was not stored");

  // The changed filter keeps a changed row, Everything keeps the rest too, and
  // clicking a row focuses it.
  const changed = await evaluate('document.querySelectorAll(".diff-row").length');
  await clickText(".filter-button", "Everything");
  await waitFor(() => evaluate(`document.querySelectorAll(".diff-row").length >= ${changed}`), "Everything shows fewer rows than the changed filter");
  await click(".diff-row");
  await waitFor(() => evaluate('!!document.querySelector(".diff-row.focused")'), "clicking a row did not focus it");

  // A row with moves fills both boards. It opens at the first divergence, so
  // forward may already be at the end; back always has somewhere to go.
  await evaluate(`(() => {
    const rows = [...document.querySelectorAll(".diff-row")];
    (rows.find(row => row.querySelector(".diff-change").textContent.trim() === "added") || rows[0]).click();
  })()`);
  await waitFor(async () => await evaluate('document.querySelectorAll(".compare-boards .compare-side").length === 2') && !!(await plyLabel()), "the two boards did not fill");
  const ply = await plyLabel();
  await waitFor(() => evaluate('document.querySelector(".ply-back")?.disabled === false'), "the boards cannot step back");
  await click(".ply-back");
  await waitFor(async () => await plyLabel() !== ply, "stepping back did not move the boards");

  // Export saves diff.md, naming both studies.
  await evaluate(`(() => {
    const create = URL.createObjectURL.bind(URL);
    URL.createObjectURL = blob => { blob.text().then(text => { window.exported = text; }); return create(blob); };
    window.realClick = HTMLAnchorElement.prototype.click;
    HTMLAnchorElement.prototype.click = function () { window.exportedName = this.download; };
  })()`);
  await click(".compare-export");
  await waitFor(() => evaluate('window.exportedName === "diff.md" && typeof window.exported === "string"'), "Export did not save diff.md");
  const markdown = await evaluate('(() => { HTMLAnchorElement.prototype.click = window.realClick; return window.exported; })()');
  assert.ok(markdown.includes(left) && markdown.includes(right), "the export does not name both studies");

  // A completed chapter shows a badge once the comparison runs again.
  assert.ok(await evaluate(`(async () => {
    const study = (await (await fetch("/api/studies")).json()).find(s => s.title === ${JSON.stringify(right)});
    const chapters = await (await fetch("/api/studies/" + study.id + "/chapters")).json();
    const response = await fetch("/api/studies/" + study.id + "/progress", {method: "PUT", headers: {"content-type": "application/json"},
      body: JSON.stringify({chapter_id: chapters[0].id, board_id: chapters[0].primary_board_id, user: "you", completed: true})});
    return response.ok;
  })()`), "the chapter could not be marked done");
  await click(".compare-run");
  await waitFor(() => evaluate('document.querySelectorAll(".progress-badge").length >= 1'), "a completed chapter shows no badge");

  // Ask hands the comparison to the Assistant with a question naming both studies.
  await click(".compare-ask");
  await view("assistant");
  await waitFor(() => evaluate(`(() => {
    const draft = document.querySelector(".assistant textarea, textarea")?.value || "";
    return draft.includes(${JSON.stringify(left)}) && draft.includes(${JSON.stringify(right)});
  })()`), "Ask did not prefill a question naming both studies");

  await open("workbench", "compare");
  await waitFor(() => evaluate('!!document.querySelector(".scope-clear")'), "there is no way to clear the scope");
  await click(".scope-clear");
  await waitFor(() => evaluate('!document.querySelector(".scope-chip")'), "the scope chip stayed after clearing");
  await waitFor(async () => (await scope()).active === false, "clearing did not clear the stored scope");
  console.log("AI_COMPARE_PASS");
}, { width: 1500, height: 1000 }).catch(error => {
  console.error(error);
  console.log("AI_COMPARE_FAIL");
  process.exitCode = 1;
});
