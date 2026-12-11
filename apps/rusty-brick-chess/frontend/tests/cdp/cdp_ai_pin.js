// Pinning an Assistant conversation opens it in a tab of its own; pinning it
// again focuses that tab instead of opening another.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ evaluate, click, press, view, open }) => {
  const tabs = () => evaluate('document.querySelectorAll(".ws-tab").length');
  const pin = 'button[aria-label="Open in its own tab"]';
  await view("home");
  await open("workbench", "assistant");
  await press("button", "New chat");
  await waitFor(() => evaluate(`!!document.querySelector(${JSON.stringify(pin)})`), "the conversation has no pin control");
  const before = await tabs();
  await click(pin);
  await waitFor(async () => await tabs() === before + 1, "pinning did not open a tab");
  assert.ok(await evaluate('!!document.querySelector(\'input[type="search"]\')'), "pinning left the Assistant");
  assert.ok(await evaluate('document.querySelectorAll(".dock-tab").length > 0'), "the conversation list is empty");

  await click(pin);
  // Nothing should appear, so give it the time a new tab would take.
  await new Promise(resolve => setTimeout(resolve, 900));
  assert.equal(await tabs(), before + 1, "pinning the same conversation again opened another tab");
  console.log("AI_PIN_PASS");
}, { width: 1500, height: 1000 }).catch(error => {
  console.error(error);
  console.log("AI_PIN_FAIL");
  process.exitCode = 1;
});
