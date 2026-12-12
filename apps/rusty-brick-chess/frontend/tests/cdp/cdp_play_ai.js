// Playing an AI on the Play screen, offline: the test bot, then the "model" through the managed runtime in its
// fake mode (a stand-in server, a manifest that points at local files), stopped and started again, then a corrupt
// download. No network, no GPU.
//
// The manifest is fixed when a server starts, so this runs two app servers of its own (RBC_BIN, serving
// RBC_STATIC). Needs google-chrome, python3 with fastapi and uvicorn (RBC_KNIGHTLM_PYTHON names it), and tar.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const crypto = require("node:crypto");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { withBrowser, withServer, waitFor } = require("./browser");
const { playHelpers } = require("./play");

const root = process.env.RBC_REPO || path.resolve(__dirname, "../../../../..");
const work = fs.mkdtempSync(path.join(os.tmpdir(), "rbc-playai-"));
const sha = (b) => crypto.createHash("sha256").update(b).digest("hex");

function fixtures(corrupt) {
  const src = path.join(work, corrupt ? "src-bad" : "src");
  fs.mkdirSync(path.join(src, "knightlm-run1-short-adapter"), { recursive: true });
  const base = { "model.safetensors": "fake weights", "config.json": "{}" };
  const adapter = { "adapter_config.json": "{}", "adapter_model.safetensors": "fake adapter" };
  for (const [n, b] of Object.entries(base)) fs.writeFileSync(path.join(src, n), b);
  for (const [n, b] of Object.entries(adapter)) fs.writeFileSync(path.join(src, "knightlm-run1-short-adapter", n), b);
  const tgz = path.join(src, "adapter.tar.gz");
  execFileSync("tar", ["czf", tgz, "-C", src, "knightlm-run1-short-adapter"]);
  const spec = (n, b) => ({ name: n, size: Buffer.byteLength(b), sha256: sha(b) });
  const manifest = {
    schema: 1,
    base: {
      repo: "test/fake", revision: "0", license: "test", url_prefix: `file://${src}/`,
      files: Object.entries(base).map(([n, b]) => (corrupt && n === "model.safetensors" ? { ...spec(n, b), sha256: "0".repeat(64) } : spec(n, b))),
    },
    adapter: {
      url: `file://${tgz}`, sha256: sha(fs.readFileSync(tgz)), size: fs.statSync(tgz).size, dir: "knightlm-run1-short-adapter",
      files: Object.entries(adapter).map(([n, b]) => spec(n, b)),
    },
  };
  const file = path.join(work, corrupt ? "manifest-bad.json" : "manifest.json");
  fs.writeFileSync(file, JSON.stringify(manifest));
  return file;
}

const server = (corrupt, test) => withServer({
  RBC_KNIGHTLM_FAKE: "1", RBC_KNIGHTLM_MANIFEST: fixtures(corrupt),
  RBC_KNIGHTLM_PYTHON: process.env.RBC_KNIGHTLM_PYTHON || "python3", RBC_MODEL_CODE: root,
}, test);

server(false, good => server(true, bad => withBrowser(async (ctx) => {
  const { command, evaluate, click, setField, view } = ctx;
  const { text, openSetup, chooseAi, choose, start } = playHelpers(ctx);
  const opponent = async () => (await text(".player-bar.top .player-name")) || "";
  const assistantSaid = fragments => evaluate(`[...document.querySelectorAll(".chat-line.assistant")]
    .some(line => ${JSON.stringify(fragments)}.every(fragment => line.textContent.includes(fragment)))`);
  const noRawJson = async label => assert.ok(!/\{"[a-z_]+":/.test(await evaluate("document.body.innerText")), label);
  const playing = name => async () => await evaluate('!!document.querySelector(".play-game")') && (await opponent()).includes(name);

  // 1. The test bot, with no setup.
  await view("home");
  await openSetup();
  await chooseAi("bot");
  assert.match(await text('.play-ai-model option[value="bot"]'), /Test bot/, "the AI opponent does not offer the test bot");
  assert.ok(await evaluate('document.querySelector(".play-time").closest(".field").hidden'), "an AI game offers a clock");
  await choose("play-color", "black");
  await start();
  await waitFor(() => evaluate('document.querySelectorAll(".scoresheet .ply").length > 0'), "the bot did not move first");
  assert.ok(await evaluate('!!document.querySelector(".play-board .board")'), "the board is not shown");
  assert.ok((await opponent()).includes("Test bot") && (await text(".player-bar.top .player-detail") || "").includes("Random"), "the bot is not named as a test bot");
  await waitFor(() => assistantSaid(["test bot", "random"]), "the bot did not say it is a test bot that plays random moves");
  await setField(".chat-input", "Are you strong?");
  await click(".chat-send");
  await waitFor(() => assistantSaid(["Are you strong?"]), "the chat reply did not echo the question");

  // 2. The model, through the managed runtime in its fake mode.
  await openSetup();
  await chooseAi("knightlm");
  await waitFor(() => evaluate('!!document.querySelector(".playai-get")'), "the model panel offers no download");
  assert.match(await text(".playai-model"), /1\.4 GB/, "the download size is not stated");
  assert.ok(await evaluate('document.querySelector(".play-start").disabled'), "Start does not wait for the model");
  await click(".playai-get");
  await waitFor(() => evaluate('document.querySelector(".playai-model")?.textContent.includes("ready")'), "the model did not become ready");
  await choose("play-color", "black");
  // "ready" shows a moment before Start enables; wait for the button, not the text.
  await waitFor(() => evaluate('!document.querySelector(".play-start").disabled'), "Start did not enable for the ready model");
  await click(".play-start");
  await waitFor(playing("KnightLM"), "the model game did not start", 60000);
  await waitFor(() => assistantSaid(["Fake coach"]), "the model did not move and talk");
  await noRawJson("raw JSON is on screen");

  // Stop frees the model's memory; the next game starts it again.
  await openSetup();
  await chooseAi("knightlm");
  await waitFor(() => evaluate('!!document.querySelector(".playai-stop")'), "the running model offers no Stop");
  await click(".playai-stop");
  await waitFor(() => evaluate('document.querySelector(".playai-model")?.textContent.includes("ready") && !document.querySelector(".playai-stop")'), "Stop did not return the model to ready");
  const stopped = await evaluate('fetch("/api/knightlm/runtime").then(r => r.json())');
  assert.equal(stopped.phase.state, "ready", "the runtime still runs after Stop");
  await waitFor(() => evaluate('!document.querySelector(".play-start").disabled'), "Start did not enable after Stop");
  await click(".play-start");
  await waitFor(playing("KnightLM"), "the model did not start again after Stop", 60000);

  // 3. A bad download is refused, said in words, and the way out is there.
  await command("Page.navigate", { url: bad });
  await view("home");
  await openSetup();
  await chooseAi("knightlm");
  await waitFor(() => evaluate('!!document.querySelector(".playai-get")'), "the model panel offers no download");
  await click(".playai-get");
  await waitFor(() => evaluate('document.querySelector(".playai-model")?.textContent.includes("checksum")'), "a corrupt download was not reported");
  await waitFor(() => evaluate('!!document.querySelector(".playai-get")'), "a corrupt download cannot be retried");
  // In the error state Start stays enabled (a crashed runtime can be retried); it must not
  // start a game on the corrupt model, and must say so in words and offer the test bot.
  await waitFor(() => evaluate('!document.querySelector(".play-start").disabled'), "Start stayed disabled after the error");
  await click(".play-start");
  await waitFor(() => evaluate('!!document.querySelector(".playai-use-bot")'), "starting on the corrupt model did not offer the test bot");
  assert.ok(!await evaluate('!!document.querySelector(".play-game")'), "a game started on the corrupt model");
  await noRawJson("raw JSON is in the error");
  await click(".playai-use-bot");
  await waitFor(playing("Test bot"), "the test bot did not start instead");
  console.log("PLAY_AI_PASS");
}, { url: good, width: 1400, height: 1000 }))).catch(error => {
  console.error(error);
  console.log("PLAY_AI_FAIL");
  process.exitCode = 1;
}).finally(() => fs.rmSync(work, { recursive: true, force: true }));
