// KnightLM through a live LAMU: load, play, sampled replies, other seats, unload.
const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");
const { playHelpers } = require("./play");

withBrowser(async (ctx) => {
  const { base, evaluate, click, clickText, setField, view } = ctx;
  const { text, status, current, openSetup, chooseAi, choose, start, move } = playHelpers(ctx);
  const wait = async (check,label) => {
    const deadline=Date.now()+130000;
    while (Date.now()<deadline) {
      if (await check()) return;
      await new Promise(resolve=>setTimeout(resolve,500));
    }
    throw new Error(label);
  };
  const api=async path=>{
    const response=await fetch(new URL("/api/"+path,base));
    assert.ok(response.ok);
    return response.json();
  };
  // Back to setup without leaving the screen, so the model settings stay as set.
  const toSetup = async () => {
    await click(".play-leave");
    await waitFor(()=>evaluate('!!document.querySelector(".play-setup")'),"setup did not open");
    await evaluate('document.querySelector(".play-ai-more").open = true');
  };
  const reopen = async id => {
    await evaluate('document.querySelector(".play-recent").open = true');
    await click(`.match-card[data-match-id="${id}"]`);
    await waitFor(async ()=>(await current())===id,"game did not reopen");
  };
  const lamuStatus = () => text(".play-ai-more [role=status]");
  await view("home");
  await openSetup();
  await wait(()=>evaluate('!!document.querySelector(\'.play-ai-model option[value="lamu"]\')'),"LAMU did not respond");
  await chooseAi("lamu");
  await evaluate('document.querySelector(".play-ai-more").open = true');
  await clickText(".play-ai-more button","Load model");
  await wait(async ()=>(await lamuStatus())?.includes("is loaded"),"KnightLM did not load");
  await evaluate(`(() => {
    const original=window.fetch.bind(window);
    window.fetch=async (...args)=>{
      const request=args[0] instanceof Request ? args[0].clone() : new Request(...args);
      const response=await original(...args);
      if (new URL(request.url).pathname.endsWith("/model-move")) {
        window.liveMoveRequest=await request.json();
        window.liveMoveResponse=await response.clone().json();
      }
      return response;
    };
  })()`);
  await choose("play-color","white");
  const id=await start();
  await waitFor(async ()=>(await status())==="Your move","KnightLM game did not open");
  const game=()=>api("ai/matches/"+id);
  assert.equal((await game()).black.model,"knightlm-smolvlm-500m");
  assert.equal((await game()).black.provider,"local:LAMU");
  assert.equal(await text(".player-bar.top .player-name"),"KnightLM");
  await move("e2","e4");
  await wait(async ()=>(await game()).moves.length===2,"KnightLM did not reply to e4");
  assert.equal(await evaluate("window.liveMoveRequest.thinking"),false);
  assert.equal(await evaluate("window.liveMoveResponse.knightlm_vote"),null);
  assert.equal(await evaluate('document.querySelector(".play-board .board [data-square]").dataset.square'),"a8");
  // On your move, a takeback removes the reply and your move.
  await click(".match-takeback");
  await waitFor(async ()=>(await game()).moves.length===0,"takeback did not return to the start");

  // Longer thinking: two samples at a low temperature.
  await toSetup();
  await evaluate('document.querySelector(".play-ai-more input[type=checkbox]").click()');
  await waitFor(()=>evaluate('!!document.querySelector(".play-ai-more select:not(.play-coach)")'),"sample controls missing");
  await setField(".play-ai-more select:not(.play-coach)","2","change");
  await setField(".play-ai-more input[type=range][min='0.1']",0.1);
  await reopen(id);
  await move("e2","e4");
  await wait(async ()=>(await game()).moves.length===2 && await evaluate('window.liveMoveRequest?.knightlm_samples===2 && !!window.liveMoveResponse.knightlm_vote'),"sampled reply did not finish");
  assert.ok(Math.abs(await evaluate("window.liveMoveRequest.knightlm_temperature") - 0.1) < 1e-6);
  const vote=await evaluate("window.liveMoveResponse.knightlm_vote");
  assert.equal(vote.samples,2);
  assert.ok(vote.winning_votes>0 && vote.legal_samples>=vote.winning_votes && vote.legal_samples<=2);
  await waitFor(async ()=>(await text(".play-game")).includes(vote.direct_move),"vote summary or direct move missing");
  await click(".match-takeback");
  await waitFor(async ()=>(await game()).moves.length===0,"second takeback did not return to the start");
  await toSetup();
  await setField(".play-ai-more select:not(.play-coach)","9","change");
  await setField(".play-ai-more input[type=range][min='0.1']",1.5);
  await reopen(id);
  await move("e2","e4");
  await wait(async ()=>(await game()).moves.length===2 && await evaluate('window.liveMoveRequest?.knightlm_samples===9'),"longer-thinking reply did not complete");
  assert.equal(await evaluate("window.liveMoveRequest.thinking"),true);
  assert.equal(await evaluate("window.liveMoveRequest.knightlm_temperature"),1.5);

  // The endpoint from Settings, then a model found by scanning this computer.
  await waitFor(()=>evaluate('!document.querySelector(".play-game button.match-takeback")?.disabled'),"model move did not leave the busy state");
  await toSetup();
  await chooseAi("default");
  await start();
  assert.equal((await api("ai/matches/"+await current())).black.model,"assistant");
  await toSetup();
  await click(".play-scan-models");
  await waitFor(()=>evaluate('[...document.querySelectorAll(".play-ai-model option")].some(option=>option.textContent.includes("Ollama"))'),"local model discovery missing");
  const choice=await evaluate('[...document.querySelectorAll(".play-ai-model option")].find(option=>option.textContent.includes("Ollama")).value');
  await chooseAi(choice);
  await start();
  await waitFor(async ()=>(await api("ai/matches/"+await current())).black.provider==="local:Ollama","discovered model seat did not start");
  await openSetup();
  await evaluate('document.querySelector(".play-recent").open = true');
  await waitFor(()=>evaluate('document.querySelectorAll(".match-card").length>=3'),"game list lost matches");
  await chooseAi("lamu");
  await evaluate('document.querySelector(".play-ai-more").open = true');
  await clickText(".play-ai-more button","Unload model");
  await wait(async ()=>(await lamuStatus())?.includes("is unloaded"),"private KnightLM did not unload");
  console.log("RBC_LIVE_MODEL_CONTROLS_PASS");
}).catch(error=>{
  console.error(error);
  console.log("RBC_LIVE_MODEL_CONTROLS_FAIL");
  process.exitCode=1;
});
