// The v2 shell: En Croissant-style workspace tabs, the command bar and the
// shortcut sheet, through the served WASM app.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ base, command, evaluate, click, view, screenshot }) => {
  await command("Page.navigate", { url: base + "?cold-launch" });
  await view("home");
  const tabs = () => evaluate(`[...document.querySelectorAll(".ws-tab")].map(t => t.querySelector(".ws-name")?.textContent.trim() ?? "(renaming)")`);
  const activeKind = () => evaluate(`document.querySelector(".ws-tab.active .ws-kind")?.className.replace("ws-kind kind-", "") || ""`);
  const key = (k, extra = {}) => evaluate(`(document.activeElement || document.body).dispatchEvent(new KeyboardEvent("keydown", Object.assign({key: ${JSON.stringify(k)}, bubbles: true, cancelable: true}, ${JSON.stringify(extra)})))`);
  const palette = async (text, expectResults = true) => {
    await key("/");
    await waitFor(() => evaluate(`!!document.querySelector(".palette-input")`), "command bar did not open");
    await evaluate(`(() => { const i = document.querySelector(".palette-input"); i.value = ${JSON.stringify(text)}; i.dispatchEvent(new Event("input", {bubbles: true})); })()`);
    await waitFor(() => evaluate(`document.querySelectorAll(${expectResults ? '".palette-item"' : '".palette-item, .palette-empty"'}).length > 0`), "command bar did not answer " + text);
  };
  const enter = () => evaluate(`document.querySelector(".palette-input").dispatchEvent(new KeyboardEvent("keydown", {key: "Enter", bubbles: true, cancelable: true}))`);

  // "+" opens a blank New tab; a second "+" reuses it instead of piling up blanks.
  assert.deepEqual(await tabs(), [], "cold launch should have no tabs");
  await click(".ws-plus");
  await view("newtab");
  await click(".ws-plus");
  assert.equal((await tabs()).length, 1, "a second + made another blank tab");
  await screenshot("newtab");

  // Choosing on the New tab page converts that tab in place.
  await click('[data-newtab="puzzles"]');
  await view("puzzles");
  assert.equal((await tabs()).length, 1, "choosing a card added a tab instead of converting");
  assert.equal(await activeKind(), "puzzles");

  // Ctrl/Alt+T opens a New tab; the strip's menu then replaces that blank too.
  await key("t", { altKey: true });
  await view("newtab");
  assert.equal((await tabs()).length, 2);
  await evaluate(`(() => { const p = document.querySelector("select.ws-new"); p.value = "analysis"; p.dispatchEvent(new Event("change", {bubbles: true})); })()`);
  await view("analysis");
  assert.equal((await tabs()).length, 2, "opening into a blank tab added a third tab");

  // The command bar plays a typed move on the Analysis board, and refuses an illegal one.
  await palette("e4");
  assert.match(await evaluate(`document.querySelector(".palette-item").textContent`), /e4/, "e4 was not offered as a move");
  await enter();
  await waitFor(() => evaluate(`!document.querySelector(".palette")`), "command bar did not close after Enter");
  await waitFor(() => evaluate(`[...document.querySelectorAll(".tree .tnode")].some(n => n.textContent.includes("e4"))`), "typed move was not played");
  await palette("Ke2", false);
  const offered = await evaluate(`[...document.querySelectorAll(".palette-item")].map(i => i.textContent)`);
  assert.ok(!offered.some(t => t.startsWith("Play")), "an illegal move was offered: " + offered.join(" | "));
  await key("Escape");
  await waitFor(() => evaluate(`!document.querySelector(".palette")`), "Escape did not close the command bar");

  // A tab with unsaved moves asks before closing; Cancel keeps it, discard closes it.
  await click(".ws-tab.active .ws-close");
  await waitFor(() => evaluate(`!!document.querySelector('[role="alertdialog"]')`), "unsaved tab closed without asking");
  await screenshot("close-prompt");
  // A real mouse press, because .click() also reaches a button the pointer cannot hit.
  const cancel = await evaluate(`(() => {
    const button = document.querySelector('[role="alertdialog"] .btn.ghost');
    const r = button.getBoundingClientRect();
    const point = {x: r.left + r.width / 2, y: r.top + r.height / 2};
    return button.contains(document.elementFromPoint(point.x, point.y)) && point;
  })()`);
  assert.ok(cancel, "the mouse cannot reach Cancel");
  for (const type of ["mousePressed", "mouseReleased"]) {
    await command("Input.dispatchMouseEvent", { type, ...cancel, button: "left", clickCount: 1 });
  }
  await waitFor(() => evaluate(`!document.querySelector('[role="alertdialog"]')`), "Cancel did not close the prompt");
  assert.equal((await tabs()).length, 2, "Cancel closed the tab");

  // Right-click: Duplicate copies the analysis tab.
  await evaluate(`document.querySelector(".ws-tab.active").dispatchEvent(new MouseEvent("contextmenu", {bubbles: true, clientX: 300, clientY: 80}))`);
  await waitFor(() => evaluate(`!!document.querySelector(".ctx")`), "tab menu did not open");
  await screenshot("tab-menu");
  await evaluate(`[...document.querySelectorAll(".ctx button")][1].click()`);
  await waitFor(async () => (await tabs()).length === 3, "Duplicate did not add a tab");
  assert.match((await tabs())[2], /\(2\)$/, "duplicate is not named as a copy");

  // The menu moves a tab; the last tab cannot move further right.
  const order = await tabs();
  await evaluate(`document.querySelectorAll(".ws-tab")[2].dispatchEvent(new MouseEvent("contextmenu", {bubbles: true, clientX: 300, clientY: 80}))`);
  await waitFor(() => evaluate(`!!document.querySelector(".ctx")`), "tab menu did not open on the last tab");
  const menuItem = label => `[...document.querySelectorAll(".ctx button")].find(b => b.textContent.trim() === ${JSON.stringify(label)})`;
  assert.equal(await evaluate(`${menuItem("Move right")}.disabled`), true, "the last tab offers Move right");
  await evaluate(`${menuItem("Move left")}.click()`);
  await waitFor(async () => JSON.stringify(await tabs()) === JSON.stringify([order[0], order[2], order[1]]), "Move left did not move the tab");
  await evaluate(`document.querySelectorAll(".ws-tab")[1].dispatchEvent(new MouseEvent("contextmenu", {bubbles: true, clientX: 300, clientY: 80}))`);
  await waitFor(() => evaluate(`!!document.querySelector(".ctx")`), "tab menu did not open on the moved tab");
  await evaluate(`${menuItem("Move right")}.click()`);
  await waitFor(async () => JSON.stringify(await tabs()) === JSON.stringify(order), "Move right did not move the tab back");

  // F2 renames the focused tab.
  await evaluate(`document.querySelector(".ws-tab.active .ws-name").focus()`);
  await key("F2");
  await waitFor(() => evaluate(`document.activeElement?.classList.contains("ws-rename")`), "F2 did not start a rename");
  await evaluate(`(() => { const i = document.querySelector(".ws-rename"); i.value = "Typed line"; i.dispatchEvent(new Event("input", {bubbles: true})); i.dispatchEvent(new KeyboardEvent("keydown", {key: "Enter", bubbles: true})); })()`);
  await waitFor(async () => (await tabs()).includes("Typed line"), "F2 rename did not save");

  // Clicking away from a rename saves it, no Enter needed.
  await evaluate(`document.querySelector(".ws-tab.active .ws-name").focus()`);
  await key("F2");
  await waitFor(() => evaluate(`document.activeElement?.classList.contains("ws-rename")`), "F2 did not start the second rename");
  await evaluate(`(() => { const i = document.querySelector(".ws-rename"); i.value = "Clicked away"; i.dispatchEvent(new Event("input", {bubbles: true})); i.blur(); })()`);
  await waitFor(async () => (await tabs()).includes("Clicked away") && !(await evaluate(`!!document.querySelector(".ws-rename")`)), "clicking away did not save the rename");
  // Escape still cancels: the blur that follows saves nothing.
  await evaluate(`document.querySelector(".ws-tab.active .ws-name").focus()`);
  await key("F2");
  await waitFor(() => evaluate(`document.activeElement?.classList.contains("ws-rename")`), "F2 did not start the third rename");
  await evaluate(`(() => { const i = document.querySelector(".ws-rename"); i.value = "Not kept"; i.dispatchEvent(new Event("input", {bubbles: true})); i.dispatchEvent(new KeyboardEvent("keydown", {key: "Escape", bubbles: true})); })()`);
  await waitFor(async () => !(await evaluate(`!!document.querySelector(".ws-rename")`)), "Escape did not end the rename");
  assert.ok(!(await tabs()).includes("Not kept") && (await tabs()).includes("Clicked away"), "Escape saved the rename");
  await evaluate(`document.querySelector(".ws-tab.active .ws-name").focus()`);
  await key("F2");
  await waitFor(() => evaluate(`document.activeElement?.classList.contains("ws-rename")`), "F2 did not start the last rename");
  await evaluate(`(() => { const i = document.querySelector(".ws-rename"); i.value = "Typed line"; i.dispatchEvent(new Event("input", {bubbles: true})); i.dispatchEvent(new KeyboardEvent("keydown", {key: "Enter", bubbles: true})); })()`);
  await waitFor(async () => (await tabs()).includes("Typed line"), "renaming back did not save");

  // Alt+1 and Alt+9 pick tabs by position; middle-click closes.
  await key("1", { altKey: true });
  await view("puzzles");
  await key("9", { altKey: true });
  await waitFor(async () => (await evaluate(`document.querySelector(".ws-tab.active .ws-name")?.textContent`)) === "Typed line", "Alt+9 did not pick the last tab");
  await evaluate(`document.querySelector(".ws-tab").dispatchEvent(new MouseEvent("auxclick", {bubbles: true, button: 1}))`);
  await waitFor(async () => (await tabs()).length === 2, "middle-click did not close the puzzles tab");

  // Close others keeps a tab with unsaved moves rather than dropping them.
  await evaluate(`document.querySelector(".ws-tab.active").dispatchEvent(new MouseEvent("contextmenu", {bubbles: true, clientX: 300, clientY: 80}))`);
  await evaluate(`[...document.querySelectorAll(".ctx button")][3].click()`);
  assert.equal((await tabs()).length, 2, "Close others dropped a tab with unsaved moves");

  // Discarding closes; closing the last tab leaves a New tab, as En Croissant does.
  for (let i = 0; i < 2; i++) {
    await click(".ws-tab.active .ws-close");
    await waitFor(() => evaluate(`!!document.querySelector('[role="alertdialog"]')`), "unsaved tab closed without asking");
    await evaluate(`document.querySelector('[role="alertdialog"] .btn:not(.primary):not(.ghost)').click()`);
  }
  await view("newtab");
  assert.deepEqual(await tabs(), ["New tab"], "closing the last tab did not leave a New tab");

  // The command bar goes to pages; "?" lists the shortcuts.
  await palette("sett");
  await enter();
  await view("settings");
  await key("?");
  await waitFor(() => evaluate(`document.querySelectorAll(".keys dt").length >= 8`), "shortcut sheet did not open");
  await screenshot("shortcuts");
  await key("Escape");
  await waitFor(() => evaluate(`!document.querySelector(".keys")`), "Escape did not close the shortcut sheet");

  // "/" typed into a text field is text, not the command bar.
  await evaluate(`(() => { const i = document.querySelector("input[type=text], input:not([type])"); i.focus(); })()`);
  await key("/");
  assert.equal(await evaluate(`!!document.querySelector(".palette")`), false, "/ in a text field opened the command bar");

  // Hovering a tab changes no tab's size or place, so a neighbour never slides
  // under the pointer between aiming and clicking.
  await command("Input.dispatchMouseEvent", { type: "mouseMoved", x: 5, y: 600 });
  const boxes = () => evaluate(`[...document.querySelectorAll(".ws-tab")].map(t => { const r = t.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.width)]; })`);
  const before = await boxes();
  assert.ok(before.length >= 1, "no tabs to hover");
  const target = await evaluate(`(() => { const r = document.querySelectorAll(".ws-tab")[0].getBoundingClientRect(); return {x: r.left + r.width / 3, y: r.top + r.height / 2}; })()`);
  await command("Input.dispatchMouseEvent", { type: "mouseMoved", ...target });
  await waitFor(() => evaluate(`getComputedStyle(document.querySelectorAll(".ws-tab")[0].querySelector(".ws-close")).opacity === "1"`), "hover did not show the close button");
  assert.deepEqual(await boxes(), before, "hovering a tab moved or resized the tabs");
  await screenshot("tab-hover");
  await command("Input.dispatchMouseEvent", { type: "mouseMoved", x: 5, y: 600 });

  console.log("RBC_SHELL_TABS_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_SHELL_TABS_FAIL");
  process.exitCode = 1;
});
