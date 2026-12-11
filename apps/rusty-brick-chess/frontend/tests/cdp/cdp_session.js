// Session restore: a reload returns to the same tabs, and it still works after
// localStorage is cleared, because the client id is also kept in a cookie.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, on, evaluate, view }) => {
  let loads = 0;
  await command("Page.enable");
  on("Page.loadEventFired", () => loads++);
  const reload = async () => {
    const before = loads;
    await command("Page.reload");
    await waitFor(() => loads > before, "the page did not finish reloading");
  };
  const tabs = () => evaluate('[...document.querySelectorAll(".ws-tab")].map(tab => tab.textContent.trim())');
  const restored = (titles, label) => waitFor(async () => JSON.stringify(await tabs()) === JSON.stringify(titles)
    && await evaluate('!!localStorage.getItem("rbc.client")'), label);
  const newAnalysisTab = () => evaluate(`(() => {
    const pick = document.querySelector("select.ws-new");
    pick.value = "analysis";
    pick.dispatchEvent(new Event("change", {bubbles: true}));
  })()`);

  // Two tabs from the strip, so there is session state that would visibly
  // disappear if restore failed.
  await view("home");
  await newAnalysisTab();
  await view("analysis");
  await newAnalysisTab();
  await waitFor(async () => (await tabs()).length === 2, "two analysis tabs did not open");
  const titles = await tabs();
  await waitFor(() => evaluate('!!localStorage.getItem("rbc.client") && /rbc_client=[^;]+/.test(document.cookie)'), "the client id is not kept in both localStorage and a cookie");

  await reload();
  await restored(titles, "a reload did not restore the same tabs");

  // Clearing localStorage must not lose it: the cookie carries the id. The server
  // copy is written a moment after the last change, so wait until it holds the tabs.
  await waitFor(() => evaluate(`fetch("/api/session?client=" + encodeURIComponent(localStorage.getItem("rbc.client")))
    .then(r => r.json()).then(s => (JSON.parse(s.payload || "{}").workspaces || []).length === ${titles.length})`), "the server never held the session");
  await evaluate("localStorage.clear()");
  await reload();
  await restored(titles, "after clearing localStorage the tabs did not come back");

  // The reset notice is shown once per browser, then not again.
  const notice = () => evaluate('document.querySelector(".session-notice")?.textContent.trim().slice(0, 120) || ""');
  await evaluate('localStorage.removeItem("rbc.resetNotice.seen")');
  await reload();
  await waitFor(async () => /Database upgraded/.test(await notice()) && /older session/.test(await notice()), "the reset notice did not show");
  await reload();
  await restored(titles, "the tabs did not come back after the notice");
  // Nothing should appear, so give the notice the time it took the first time.
  await new Promise(resolve => setTimeout(resolve, 500));
  assert.equal(await notice(), "", "the reset notice showed a second time");
  console.log("AI_SESSION_PASS");
}).catch(error => {
  console.error(error);
  console.log("AI_SESSION_FAIL");
  process.exitCode = 1;
});
