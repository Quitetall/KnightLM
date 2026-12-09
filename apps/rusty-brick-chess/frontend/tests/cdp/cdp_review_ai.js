// Asking the coach in Game Review, with a real Stockfish and the mock model:
// "Explain" names the move on the board and gets the model's answer, a question
// of your own gets one too, and with no model set up the box is not shown.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, destination, view, screenshot }) => {
  await view("home");
  const game = await evaluate(`(async () => {
    await fetch("/api/settings", {method:"PUT",headers:{"content-type":"application/json"},body:JSON.stringify({depth:8})});
    const pgn = '[White "Ann"]\\n[Black "Bob"]\\n[Result "0-1"]\\n\\n1. f3 e5 2. g4 Qh4# 0-1';
    const r = await fetch("/api/games", {method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify({pgn})});
    return (await r.json()).imported?.[0];
  })()`);
  assert.ok(game, "could not seed the game");
  await command("Page.reload");
  await view("home");
  await destination("workbench");
  await view("workbench");
  await click('[data-open-view="database"]');
  await view("database");
  await waitFor(() => evaluate(`!!document.querySelector('[data-game-id="${game}"]')`), "game not listed");
  await click(`[data-game-id="${game}"]`);
  await view("analysis");
  await waitFor(() => evaluate(`[...document.querySelectorAll(".review-open")].some(b => b.offsetParent)`), "Analysis has no Review button");
  await evaluate(`[...document.querySelectorAll(".review-open")].find(b => b.offsetParent).click()`);
  await waitFor(() => evaluate(`!!document.querySelector('[data-accuracy="white"]')`), "the engine's verdict did not arrive");
  await waitFor(() => evaluate('!!document.querySelector(".review-ai")'), "no coach box with a model set up");

  const explain = '[data-review-ai="explain"]';
  assert.ok(await evaluate(`document.querySelector('${explain}').disabled`), "Explain should wait for a move");
  await click('.review-sheet [data-ply="3"]');
  await waitFor(() => evaluate(`!document.querySelector('${explain}').disabled && /Explain 2\\.g4/.test(document.querySelector('${explain}').textContent)`), "Explain does not name 2.g4");
  await click(explain);
  await waitFor(() => evaluate('[...document.querySelectorAll(".review-ai-you")].some(li => /Explain 2\\.g4/.test(li.textContent))'), "your request is not shown");
  await waitFor(() => evaluate('[...document.querySelectorAll(".review-ai-coach")].some(li => li.textContent.includes("hello from the mock"))'), "the model's answer is not shown");

  await evaluate(`(() => {
    const input = document.querySelector("#review-ai-question");
    input.value = "What was the better idea for White?";
    input.dispatchEvent(new Event("input", {bubbles: true}));
    input.form.requestSubmit();
    return true;
  })()`);
  await waitFor(() => evaluate('document.querySelectorAll(".review-ai-coach:not(.review-ai-busy)").length === 2'), "a question got no answer");
  assert.ok(await evaluate('[...document.querySelectorAll(".review-ai-you")].some(li => li.textContent.includes("What was the better idea for White?"))'), "your question is not shown as you typed it");
  await screenshot("review-ai");

  // With no model, there is nothing to ask.
  await destination("settings");
  await view("settings");
  await evaluate(`(() => {
    const input = [...document.querySelectorAll(".settings-form input")].find(i => i.value.includes("/v1/chat"));
    input.value = "";
    input.dispatchEvent(new Event("input", {bubbles: true}));
    return true;
  })()`);
  await destination("workbench");
  await view("workbench");
  await click('[data-open-view="review"]');
  await view("review");
  await waitFor(() => evaluate('!!document.querySelector(".review-coach")'), "the review did not come back");
  await new Promise(resolve => setTimeout(resolve, 300));
  assert.ok(!await evaluate('!!document.querySelector(".review-ai")'), "the coach box shows with no model");
  console.log("RBC_REVIEW_AI_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_REVIEW_AI_FAIL");
  process.exitCode = 1;
});
