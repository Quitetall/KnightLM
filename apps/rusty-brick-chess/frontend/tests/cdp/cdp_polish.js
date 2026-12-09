// The UI v2 polish pass, on an empty Library:
// - the Library and the Openings explorer say what to do when they have nothing
//   to show;
// - the animation speed is a choice of four, saved with the settings;
// - a reduced-motion system turns transitions off;
// - Tab shows a focus ring;
// - the Spanish navigation is translated.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, clickText, setField, destination, view, screenshot }) => {
  await view("home");
  const games = await evaluate('fetch("/api/games").then(r => r.json()).then(g => (g.games || g).length)');
  assert.equal(games, 0, "this check needs an empty Library");

  await destination("workbench");
  await view("workbench");
  await click('[data-open-view="database"]');
  await view("database");
  await waitFor(() => evaluate('!!document.querySelector(".lib-empty")'), "the empty Library says nothing");
  assert.match(await evaluate('document.querySelector(".lib-empty").textContent'), /No games here yet/);
  await click(".lib-empty button");
  await waitFor(() => evaluate('document.querySelector("details.lib-tools").open'), "Import games did not open the import tools");
  await screenshot("library-empty");

  await destination("train");
  await view("train");
  await click('[data-open-view="openings"]');
  await view("openings");
  await waitFor(() => evaluate('!!document.querySelector(".explorer-empty")'), "the empty explorer says nothing");
  assert.match(await evaluate('document.querySelector(".explorer-empty").textContent'), /Import games in the Library/);

  // Animation speed: four choices, saved.
  await destination("settings");
  await view("settings");
  const options = await evaluate('[...document.querySelectorAll("select.animation-speed option")].map(o => o.value + ":" + o.textContent.trim()).join(" ")');
  assert.equal(options, "0:Off 120:Fast 200:Normal 320:Slow");
  await setField("select.animation-speed", "320", "change");
  await clickText(".settings-form button", "Save");
  await waitFor(() => evaluate('fetch("/api/settings").then(r => r.json()).then(s => s.piece_animation_ms === 320)'), "the speed was not saved");

  // Reduced motion: transitions stop.
  const duration = () => evaluate('getComputedStyle(document.querySelector("select.animation-speed")).transitionDuration');
  await command("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
  await waitFor(async () => parseFloat(await duration()) < 0.001, "reduced motion left transitions on");
  await command("Emulation.setEmulatedMedia", { features: [] });

  // Tab shows a focus ring.
  await evaluate('document.activeElement?.blur(); true');
  await command("Input.dispatchKeyEvent", { type: "keyDown", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
  await command("Input.dispatchKeyEvent", { type: "keyUp", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
  const ring = await evaluate('(() => { const el = document.activeElement; const s = getComputedStyle(el); return el !== document.body && s.outlineStyle !== "none" && parseFloat(s.outlineWidth) >= 2; })()');
  assert.ok(ring, "the focused control shows no ring");

  // Spanish.
  await setField(".settings-form select", "es", "change");
  await waitFor(() => evaluate('[...document.querySelectorAll(".sidebar *")].some(el => el.textContent.trim() === "Entrenar") || document.documentElement.lang === "es"'), "the language did not change");
  await destination("train");
  await view("train");
  await waitFor(() => evaluate('(t => !!t && !t.includes("Puzzles"))(document.querySelector(\'[data-open-view="puzzles"]\')?.textContent)'), "Puzzles is not translated");
  console.log("RBC_POLISH_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_POLISH_FAIL");
  process.exitCode = 1;
});
