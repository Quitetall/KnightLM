// RBCUI-LIB-06. Exercise authoring from Library and continue the same study in Train.
// New study opens with its first chapter; a duplicated chapter is renamed, and
// the name survives a reload.
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, clickText, setField, view, open }) => {
  await view("home");
  await open("workbench", "database");
  await clickText('main button', 'Studies');
  await view("study");
  await click(".study-new");
  await waitFor(() => evaluate('!!document.querySelector(".study-title")'), "new study did not open");
  await setField(".study-title", "Parity study", "change");
  const record = () => evaluate('fetch("/api/studies").then(response => response.json()).then(rows => rows[0])');
  await waitFor(async () => (await record())?.title === "Parity study", "study title did not persist");
  const id = (await record()).id;
  const chapters = () => evaluate(`fetch("/api/studies/${id}/chapters").then(response => response.json())`);
  await waitFor(async () => (await chapters()).map(chapter => chapter.title).join() === "Chapter 1", "New study did not make its first chapter");
  for (const [i,title] of ["Openings","Tactics"].entries()) {
    await setField(".chapter-title", title);
    await click(".chapter-add");
    await waitFor(async () => (await chapters()).length === i + 2, "chapter did not persist: " + title);
  }
  await waitFor(() => evaluate('document.querySelectorAll(".chapter-row").length === 3'), "chapters not displayed");
  const selectChapter = title => evaluate(`(() => {
    const row = [...document.querySelectorAll(".chapter-row")].find(row => row.querySelector(".chapter-name")?.textContent.trim() === ${JSON.stringify(title)});
    if (!row) return false;
    row.click();
    return true;
  })()`);
  if (!await selectChapter("Tactics")) throw new Error("Tactics missing");
  await setField(".study-description", "Shared authoring fixture", "change");
  await waitFor(async () => (await record())?.description_md === "Shared authoring fixture", "description did not save");
  await setField(".study-tags", "opening, tactics", "change");
  await waitFor(async () => JSON.parse((await record())?.tags_json || "[]").includes("tactics"), "tags did not save");
  await click(".chapter-row:first-child .chapter-duplicate");
  await waitFor(() => evaluate('document.querySelectorAll(".chapter-row").length === 4'), "chapter duplicate missing");
  const duplicate = (await chapters()).find(chapter => chapter.title.includes("copy"));
  if (!duplicate) throw new Error("could not identify duplicate");
  // Rename the copy: Escape keeps the old name, Enter saves the new one.
  const renameCopy = async (name, key) => {
    const opened = await evaluate(`(() => {
      const row = [...document.querySelectorAll(".chapter-row")].find(row => row.querySelector(".chapter-name")?.textContent.includes("copy"));
      row?.querySelector(".chapter-rename").click();
      return !!row;
    })()`);
    if (!opened) throw new Error("no Rename on the copy");
    await waitFor(() => evaluate('document.activeElement?.classList.contains("chapter-name-input")'), "the name field did not take focus");
    await evaluate(`(() => {
      const input = document.querySelector(".chapter-name-input");
      input.value = ${JSON.stringify(name)};
      input.dispatchEvent(new KeyboardEvent("keydown", {key: ${JSON.stringify(key)}, bubbles: true}));
    })()`);
  };
  await renameCopy("Not saved", "Escape");
  await waitFor(() => evaluate('!document.querySelector(".chapter-name-input")'), "Escape did not close the name field");
  await new Promise(resolve => setTimeout(resolve, 300));
  if ((await chapters()).some(chapter => chapter.title === "Not saved")) throw new Error("Escape saved the name");
  await renameCopy("Variations", "Enter");
  await waitFor(async () => (await chapters()).some(chapter => chapter.id === duplicate.id && chapter.title === "Variations"), "the new name was not saved");
  await command("Page.reload");
  // Page.reload answers before the app is back: wait for the reloaded page to mount.
  await waitFor(() => evaluate('performance.getEntriesByType("navigation")[0]?.type === "reload" && !!document.querySelector("main")?.dataset.view && !!document.querySelector(\'[data-destination="train"]\')'), "the app did not come back after a reload");
  await open("train", "study");
  await waitFor(() => evaluate(`(() => {
    const row = [...document.querySelectorAll(".study-row")].find(row => row.textContent.includes("Parity study"));
    row?.click();
    return !!row;
  })()`), "the study is not listed after a reload");
  await waitFor(() => evaluate('[...document.querySelectorAll(".chapter-row .chapter-name")].some(name => name.textContent.trim() === "Variations")'), "the new name did not survive a reload");
  await selectChapter("Tactics");
  const before = (await chapters()).map(chapter => chapter.id).join(",");
  await click(".chapter-row:last-child .chapter-up");
  await waitFor(async () => (await chapters()).map(chapter => chapter.id).join(",") !== before, "chapter did not reorder");
  const deleteCopy = await evaluate(`(() => {
    const row = [...document.querySelectorAll(".chapter-row")].find(row => row.querySelector(".chapter-name")?.textContent.trim() === "Variations");
    if (!row) return false;
    row.querySelector(".chapter-delete").click();
    return true;
  })()`);
  if (!deleteCopy) throw new Error("duplicate delete control missing");
  await waitFor(async () => (await chapters()).length === 3 && !(await chapters()).some(chapter => chapter.id === duplicate.id), "wrong chapter deleted");
  await selectChapter("Tactics");
  await evaluate(`[...document.querySelectorAll(".chapter-row")].find(row => row.querySelector(".chapter-name")?.textContent.trim() === "Tactics").querySelector(".chapter-done input").click()`);
  await waitFor(() => evaluate('document.querySelector(".study-progress")?.textContent.trim() === "1/3"'), "study progress did not update");

  await open("train", "study");
  await waitFor(() => evaluate('document.querySelector(".study-row")?.textContent.includes("Parity study")'), "Train did not show the same study");
  await click(".study-row");
  await waitFor(() => evaluate('document.querySelector(".chapter-row.selected .chapter-name")?.textContent.trim() === "Tactics" && document.querySelector(".chapter-row.selected input")?.checked'), "Train did not restore the same chapter and progress");
  const reopened = await record();
  if (reopened?.id !== id || reopened?.description_md !== "Shared authoring fixture") throw new Error("study identity or metadata changed across entry points");
  console.log("RBC_STUDY_AUTHORING_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_STUDY_AUTHORING_FAIL");
  process.exitCode = 1;
});
