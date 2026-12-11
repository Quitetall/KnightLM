// The Assistant's accessibility and translation: landmarks, live regions, the
// names a screen reader gets, and that switching language actually switches.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ evaluate, click, press, setField, destination, view, open }) => {
  // The language is stored in the database, not in this tab, so the suite sets
  // the one it starts from and puts English back at the end: a run left in
  // Spanish made every later suite against the same database look for English
  // labels and fail.
  const setLanguage = async code => {
    await destination("settings");
    await view("settings");
    const select = `[...document.querySelectorAll("select")].find(s => [...s.options].some(o => o.value === ${JSON.stringify(code)}))`;
    await waitFor(() => evaluate(`!!${select}`), "no language choice: " + code);
    await evaluate(`(() => { const select = ${select}; select.value = ${JSON.stringify(code)}; select.dispatchEvent(new Event("change", {bubbles: true})); })()`);
    await waitFor(() => evaluate(`fetch("/api/settings").then(r => r.json()).then(s => s.language === ${JSON.stringify(code)})`), "the language was not saved: " + code);
  };
  const placeholder = () => evaluate('document.querySelector(".composer")?.getAttribute("placeholder") || ""');

  await view("home");
  await setLanguage("en");

  // Landmarks and the skip link, on the shell rather than any one tab.
  const skip = await evaluate(`(() => {
    const link = document.querySelector(".skip-link");
    const id = (link?.getAttribute("href") || "").replace("#", "");
    return {href: link?.getAttribute("href"), target: Boolean(id && document.getElementById(id))};
  })()`);
  assert.ok(skip.href && skip.target, "the skip link leads nowhere: " + JSON.stringify(skip));
  assert.ok(await evaluate('!!document.querySelector("main")'), "there is no main landmark");
  assert.ok(await evaluate('(() => { const link = document.querySelector(".skip-link"); link.focus(); return document.activeElement === link; })()'), "the skip link cannot take focus");
  assert.ok(await evaluate(`[...document.styleSheets].flatMap(sheet => { try { return [...sheet.cssRules].map(rule => rule.cssText); } catch { return []; } })
    .some(rule => rule.includes(":focus-visible"))`), "there is no focus ring for keyboard users");

  await open("workbench", "assistant");
  await press("button", "New chat");
  await waitFor(() => evaluate('!!document.querySelector(".composer")'), "the composer is missing");

  // The composer announces its role, and whether the palette is open.
  const composer = await evaluate('(() => { const t = document.querySelector(".composer"); return {role: t.getAttribute("role"), label: t.getAttribute("aria-label")}; })()');
  assert.ok(composer.role === "combobox" && composer.label, "the composer is not a named combobox: " + JSON.stringify(composer));
  // Typing "/" opens a listbox of options with selection state.
  await evaluate('(() => { const t = document.querySelector(".composer"); t.focus(); t.value = "/"; t.dispatchEvent(new Event("input", {bubbles: true})); })()');
  await waitFor(() => evaluate('!!document.querySelector(".composer-palette")'), "typing / did not open the palette");
  const palette = await evaluate(`(() => {
    const list = document.querySelector(".composer-palette");
    const options = [...list.querySelectorAll(".item")];
    return {role: list.getAttribute("role"), options: options.length, firstRole: options[0]?.getAttribute("role"),
      selected: options.filter(o => o.getAttribute("aria-selected") === "true").length,
      expanded: document.querySelector(".composer").getAttribute("aria-expanded")};
  })()`);
  assert.ok(palette.role === "listbox" && palette.options >= 3 && palette.firstRole === "option" && palette.selected === 1 && palette.expanded === "true",
    "the palette is not an announced listbox: " + JSON.stringify(palette));
  await setField(".composer", "");

  // An attachment chip's remove control has a name.
  await setField(".composer", "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1");
  await click(".attach-fen");
  await waitFor(() => evaluate('!!document.querySelector(".chip-remove")?.getAttribute("aria-label")'), "an attachment's remove control has no name");

  // Live regions: the transcript and the sending line are announced politely.
  assert.ok(await evaluate('document.querySelectorAll(\'[role="status"], [aria-live="polite"]\').length >= 1'), "nothing on the Assistant is a live region");

  // The no-provider banner appears exactly when no model URL is configured.
  const modelUrl = await evaluate('fetch("/api/settings").then(r => r.json()).then(s => (s.model_url || "").trim())');
  await waitFor(async () => await evaluate('!!document.querySelector(".provider-missing")') === !modelUrl,
    "the no-provider banner disagrees with the model URL: " + JSON.stringify(modelUrl));

  // Switching to Spanish changes the Assistant's own strings.
  const english = await placeholder();
  await setLanguage("es");
  try {
    await open("workbench", "assistant");
    await waitFor(async () => { const spanish = await placeholder(); return spanish && spanish !== english; }, "switching to Spanish did not translate the Assistant");
  } finally {
    await setLanguage("en");
  }
  console.log("AI_I18N_A11Y_PASS");
}, { width: 1500, height: 1000 }).catch(error => {
  console.error(error);
  console.log("AI_I18N_A11Y_FAIL");
  process.exitCode = 1;
});
