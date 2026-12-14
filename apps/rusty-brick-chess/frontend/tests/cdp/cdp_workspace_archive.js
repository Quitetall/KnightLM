// Renaming a tab renames its server workspace; closing it archives the
// workspace with its boards, and the board tree reopens it.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ evaluate, click, press, setField, view, watchFetch, fetched, hold, release }) => {
  await view("home");
  const open = () => evaluate('fetch("/api/workspaces").then(r => r.json())');
  const closed = () => evaluate('fetch("/api/workspaces?archived=true").then(r => r.json())');
  const one = id => evaluate(`fetch("/api/workspaces/${id}").then(r => r.json())`);
  const boards = id => evaluate(`fetch("/api/workspaces/${id}/boards").then(r => r.json())`);

  await setField(".ws-new", "analysis", "change");
  await view("analysis");
  let workspace;
  await waitFor(async () => (workspace = (await open())[0]?.id), "the tab's workspace was not saved");
  await press(".boards button", "New board");
  await waitFor(async () => (await boards(workspace)).length === 1, "the board was not stored");

  // Rename by double-clicking the tab's name.
  await evaluate(`document.querySelector(".ws-tab.active .ws-name").dispatchEvent(new MouseEvent("dblclick",{bubbles:true}))`);
  await waitFor(() => evaluate('!!document.querySelector(".ws-rename")'), "the rename field did not open");
  await evaluate(`(() => {
    const field = document.querySelector(".ws-rename");
    field.value = "Najdorf prep";
    field.dispatchEvent(new Event("input", {bubbles: true}));
    field.dispatchEvent(new Event("change", {bubbles: true}));
  })()`);
  await waitFor(async () => (await one(workspace)).title === "Najdorf prep", "the server workspace kept its old title");
  await waitFor(() => evaluate('document.querySelector(".ws-tab.active .ws-name")?.textContent.trim() === "Najdorf prep"'), "the tab did not take the title");

  // The Closed workspaces list is open while the tab closes: it shows the
  // closed workspace without being opened again.
  await evaluate(`(() => {
    document.querySelector(".side-boards").open = true;
    document.querySelector(".closed-workspaces").open = true;
  })()`);

  // Close archives it; its board stays.
  await click(".ws-tab.active .ws-close");
  await waitFor(async () => !(await open()).some(item => item.id === workspace), "a closed tab's workspace is still listed as open");
  await waitFor(async () => (await closed()).some(item => item.id === workspace), "the closed workspace is not offered to reopen");
  assert.equal((await boards(workspace)).length, 1, "closing removed the workspace's board");
  assert.ok(await evaluate(`![...document.querySelectorAll(".ws-name")].some(tab => tab.textContent.trim() === "Najdorf prep")`));

  // The board tree lists closed workspaces and reopens one with its boards.
  await waitFor(() => evaluate('[...document.querySelectorAll(".ws-reopen")].some(b => b.getAttribute("aria-label") === "Reopen Najdorf prep")'),
    "the closed workspace is not listed in the board tree");
  await evaluate('[...document.querySelectorAll(".ws-reopen")].find(b => b.getAttribute("aria-label") === "Reopen Najdorf prep").click()');
  await waitFor(() => evaluate('document.querySelector(".ws-tab.active .ws-name")?.textContent.trim() === "Najdorf prep"'), "the reopened workspace has no tab");
  await view("analysis");
  await waitFor(() => evaluate('document.querySelectorAll(".boards .board-chip").length === 1'), "the reopened tab does not show its board");
  await waitFor(async () => (await open()).some(item => item.id === workspace), "the reopened workspace is not open on the server");
  assert.ok(!(await closed()).some(item => item.id === workspace));

  // A tab closed before its server workspace was made leaves none open.
  const create = "POST /api/workspaces";
  const archive = "POST /api/workspaces/{id}/archive";
  await watchFetch(create);
  await watchFetch(archive);
  await hold(create);
  await setField(".ws-new", "analysis", "change");
  await waitFor(async () => (await fetched(create)).some(call => call.held), "the new tab's workspace was not requested");
  await click(".ws-tab.active .ws-close");
  await release(create);
  let orphan;
  await waitFor(async () => (orphan = (await fetched(create)).at(-1)?.response?.id), "the held create did not answer");
  await waitFor(async () => (await fetched(archive)).some(call => call.path.includes(orphan) && call.status === 200),
    "the workspace of a tab closed during its create was not closed");
  assert.ok(!(await open()).some(item => item.id === orphan), "a workspace with no tab is listed as open");
  console.log("RBC_WORKSPACE_ARCHIVE_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_WORKSPACE_ARCHIVE_FAIL");
  process.exitCode = 1;
});
