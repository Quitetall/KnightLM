// A study's lifecycle on the Study page: publish lists the version, "New draft
// from v1" opens an editable draft that says where it came from while the
// original stays as it was, Reopen and publish again gives v2, Copy opens a
// copy, Lock disables the study's structure and notes until Unlock, and
// Delete asks first, is refused while locked, and ends a comparison naming it.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ evaluate, click, setField, view, open }) => {
  const title = "Lifecycle study " + Date.now().toString().slice(-6);
  await view("home");
  const study = await evaluate(`(async () => {
    const post = (path, body) => fetch(path, {method: "POST", headers: {"content-type": "application/json"}, body: JSON.stringify(body)}).then(r => r.json());
    const study = await post("/api/studies", {title: ${JSON.stringify(title)}});
    await post("/api/studies/" + study.id + "/chapters", {title: "Main", notes_md: "original notes"});
    return study.id;
  })()`);
  assert.ok(study, "the study was not seeded");
  const studies = () => evaluate('fetch("/api/studies").then(r => r.json())');
  const chapters = id => evaluate(`fetch("/api/studies/${id}/chapters").then(r => r.json())`);
  const selectedRow = () => evaluate('document.querySelector(".study-row.selected .study-row-title")?.textContent.trim()');
  const disabled = selector => evaluate(`document.querySelector(${JSON.stringify(selector)})?.disabled`);

  await open("train", "study");
  await waitFor(() => evaluate(`(() => {
    const row = [...document.querySelectorAll(".study-row")].find(row => row.textContent.includes(${JSON.stringify(title)}));
    row?.click();
    return !!row;
  })()`), "the study is not listed");
  await waitFor(() => evaluate('!!document.querySelector(".study-copy") && !!document.querySelector(".notes-editor")'), "the study did not open");
  assert.equal(await evaluate('document.querySelector(".study-versions")'), null, "a draft never published lists versions");

  // Publish: the version is listed and the study is read-only.
  await click(".study-publish");
  await waitFor(() => evaluate('!!document.querySelector(\'.study-branch[data-version="1"]\')'), "the published version is not listed");
  await waitFor(async () => (await disabled(".chapter-add")) === true, "the published study is still editable");
  assert.match(await evaluate('document.querySelector(\'.study-branch[data-version="1"]\').textContent'), /New draft from v1/);

  // New draft from v1 opens an editable draft that names its origin.
  await click('.study-branch[data-version="1"]');
  await waitFor(async () => (await selectedRow()) === title + " (draft)", "the draft did not open");
  await waitFor(() => evaluate(`document.querySelector(".study-origin")?.textContent.includes(${JSON.stringify(title)})
    && document.querySelector(".study-origin").textContent.includes("v1")`), "the draft does not say where it came from");
  await waitFor(async () => (await disabled(".chapter-add")) === false && (await disabled(".notes-editor")) === false, "the draft is not editable");
  const draft = (await studies()).find(s => s.title === title + " (draft)");
  assert.ok(draft, "the draft is not stored");
  await setField(".notes-editor", "draft notes");
  await click(".notes-save");
  await waitFor(async () => (await chapters(draft.id))[0]?.notes_md === "draft notes", "the draft's notes were not saved");
  assert.equal((await chapters(study))[0].notes_md, "original notes", "editing the draft changed the original");

  // Reopen the original and publish it again: v2.
  await evaluate(`[...document.querySelectorAll(".study-row")].find(row => row.querySelector(".study-row-title").textContent.trim() === ${JSON.stringify(title)}).click()`);
  await waitFor(() => evaluate('!!document.querySelector(".study-reopen")'), "a published study offers no Reopen");
  await click(".study-reopen");
  await waitFor(async () => (await disabled(".study-publish")) === false, "Reopen did not make a draft");
  await click(".study-publish");
  await waitFor(() => evaluate('!!document.querySelector(\'.study-branch[data-version="2"]\')'), "publishing again did not list v2");

  // Copy opens a copy.
  await click(".study-copy");
  await waitFor(async () => (await selectedRow()) === title + " (copy)", "the copy did not open");
  await waitFor(() => evaluate('document.querySelector(".study-origin")?.textContent.includes("Copy of")'), "the copy does not say what it copies");
  const copy = (await studies()).find(s => s.title === title + " (copy)");
  assert.ok(copy, "the copy is not stored");

  // Lock: the structure, notes, Publish and Delete refuse; Unlock gives them back.
  await waitFor(async () => (await disabled(".chapter-add")) === false, "the copy is not editable");
  await click(".study-lock");
  await waitFor(() => evaluate('document.querySelector(".study-lock")?.getAttribute("aria-pressed") === "true"'), "Lock did not press");
  await waitFor(async () => {
    const states = await Promise.all([".study-title", ".chapter-add", ".chapter-title", ".notes-editor", ".notes-save",
      ".study-description", ".study-tags", ".study-publish", ".study-delete", ".strip-add", ".strip-primary"].map(disabled));
    return states.every(state => state === true);
  }, "a control stayed enabled on the locked study");
  assert.ok(await evaluate('!document.querySelector(".study-locked-note").hidden'), "the locked state is not shown");
  assert.match(await evaluate('document.querySelector(".study-lifecycle").textContent'), /locked/);
  assert.match(await evaluate('document.querySelector(".study-row.selected .study-row-state").textContent'), /locked/);
  assert.equal((await studies()).find(s => s.id === copy.id).locked, true, "the lock was not stored");
  await click(".study-lock");
  await waitFor(async () => (await disabled(".chapter-add")) === false && (await disabled(".study-delete")) === false, "Unlock did not give the controls back");
  await setField(".study-title", title + " (kept copy)", "change");
  await waitFor(async () => (await studies()).find(s => s.id === copy.id)?.title === title + " (kept copy)", "the unlocked study did not take an edit");

  // Delete asks first; it ends a comparison that names the study.
  assert.ok(await evaluate(`fetch("/api/compare/scope", {method: "PUT", headers: {"content-type": "application/json"},
    body: JSON.stringify({left: ${JSON.stringify(study)}, right: ${JSON.stringify(draft.id)}})}).then(r => r.ok)`), "the comparison was not set");
  await evaluate(`[...document.querySelectorAll(".study-row")].find(row => row.querySelector(".study-row-title").textContent.trim() === ${JSON.stringify(title + " (draft)")}).click()`);
  await waitFor(async () => (await selectedRow()) === title + " (draft)", "the draft did not open again");
  await evaluate("window.confirm = () => false");
  await click(".study-delete");
  await new Promise(resolve => setTimeout(resolve, 300));
  assert.ok((await studies()).some(s => s.id === draft.id), "a declined delete removed the study");
  await evaluate("window.confirm = () => true");
  await click(".study-delete");
  await waitFor(async () => !(await studies()).some(s => s.id === draft.id), "the confirmed delete did not remove the study");
  await waitFor(async () => {
    const shown = await selectedRow();
    return shown && shown !== title + " (draft)";
  }, "another study was not opened after the delete");
  assert.equal(await evaluate('fetch("/api/compare/scope").then(r => r.json()).then(state => state.active)'), false, "the comparison naming the deleted study remains");
  console.log("RBC_STUDY_LIFECYCLE_PASS");
}, { width: 1600, height: 1000 }).catch(error => {
  console.error(error);
  console.log("RBC_STUDY_LIFECYCLE_FAIL");
  process.exitCode = 1;
});
