const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ evaluate, click, clickText, setField, view, open }) => {
  await view("home");
  await open("workbench", "assistant");
  await clickText("button", "New chat");
  await waitFor(() => evaluate('!!document.querySelector(".dock-tab.active")'), "new chat missing");
  await click('button[aria-label="Rename"]');
  await setField('input[aria-label="Rename"]', "Rail rename test");
  await clickText("button", "Save");
  await waitFor(() => evaluate('document.querySelector(".dock-tab.active")?.textContent.includes("Rail rename test")'), "rename did not persist");
  await click('button[aria-label="Rename"]');
  await setField('input[aria-label="Rename"]', "Discarded rename");
  await clickText("button", "Cancel");
  await waitFor(() => evaluate('!document.querySelector(\'input[aria-label="Rename"]\')'), "cancel did not close rename");
  assert.ok(await evaluate('document.querySelector(".dock-tab.active")?.textContent.includes("Rail rename test")'));
  assert.equal(await evaluate('document.querySelector(".dock-tab.active").textContent.includes("Discarded rename")'), false);
  const count = await evaluate('document.querySelectorAll(".dock-tab").length');
  await clickText("button", "New chat");
  await waitFor(() => evaluate(`document.querySelectorAll(".dock-tab").length === ${count + 1} && !document.querySelector(".dock-tab.active")?.textContent.includes("Rail rename test")`), "new chat did not become active");
  await clickText(".dock-tab", await evaluate('[...document.querySelectorAll(".dock-tab")].find(row=>row.textContent.includes("Rail rename test")).textContent.trim()'));
  await waitFor(() => evaluate('document.querySelector(".dock-tab.active")?.textContent.includes("Rail rename test")'), "older chat was not selected");
  await click('.dock-tab.active ~ button[aria-label="Archive"]');
  await waitFor(() => evaluate(`document.querySelectorAll(".dock-tab").length === ${count}`), "archive did not remove selected chat");
  assert.equal(await evaluate('[...document.querySelectorAll(".dock-tab")].some(row=>row.textContent.includes("Rail rename test"))'),false);
  console.log("AI_RAIL2_PASS");
}).catch(error => { console.error(error); console.log("AI_RAIL2_FAIL"); process.exitCode = 1; });
