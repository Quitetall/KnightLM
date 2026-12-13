const assert = require("node:assert/strict");
const { withBrowser, waitFor } = require("./browser");

// Settings' MCP card: how to connect, the token with Show and Rotate, and the
// scopes an agent may take without asking, each checked against what an MCP
// client then sees.
withBrowser(async ({ base, evaluate, click, destination, view }) => {
  const config = async () => (await fetch(new URL("/api/mcp/config", base))).json();
  const mcp = async (token, name, args) => (await fetch(new URL("/mcp", base), {
    method: "POST",
    headers: { "content-type": "application/json", authorization: "Bearer " + token },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args } }),
  }));
  const value = selector => evaluate(`document.querySelector(${JSON.stringify(selector)})?.value ?? null`);
  const toggle = selector => evaluate(`(() => {
    const box = document.querySelector(${JSON.stringify(selector)});
    box.checked = !box.checked;
    box.dispatchEvent(new Event("change", { bubbles: true }));
  })()`);

  await view("home");
  await destination("settings");
  await view("settings");
  await waitFor(async () => (await value(".mcp-http"))?.endsWith("/mcp"), "the MCP address is not shown");
  const first = await config();
  assert.equal(await value(".mcp-http"), first.http);
  assert.ok((await value(".mcp-stdio")).includes("rusty-brick-chess mcp"), "the stdio command is not shown");
  assert.ok((await value(".mcp-stdio")).includes("RBC_DB="), "the stdio command does not name the database");

  // The token is hidden until asked for, and Rotate replaces it.
  assert.equal(await evaluate('document.querySelector(".mcp-token").type'), "password");
  assert.equal(await value(".mcp-token"), first.token);
  await click(".mcp-token-show");
  await waitFor(() => evaluate('document.querySelector(".mcp-token").type === "text"'), "Show did not reveal the token");
  await click(".mcp-rotate");
  await waitFor(async () => (await value(".mcp-token")) !== first.token, "Rotate did not show a new token");
  const rotated = await value(".mcp-token");
  assert.equal((await config()).token, rotated, "the page shows another token than the server holds");
  assert.equal((await mcp(first.token, "list_workspaces", {})).status, 401, "the old token still works");
  assert.ok(await evaluate('document.querySelector(".mcp-status").textContent.trim().length > 0'), "Rotate said nothing");

  // A board an agent will try to write.
  const workspace = await (await fetch(new URL("/api/workspaces", base), {
    method: "POST", headers: { "content-type": "application/json" },
    body: JSON.stringify({ title: "MCP settings", kind: "analysis" }),
  })).json();
  const board = await (await fetch(new URL("/api/boards", base), {
    method: "POST", headers: { "content-type": "application/json" },
    body: JSON.stringify({ parent_kind: "workspace", parent_id: workspace.id, title: "Agent board",
      start_fen: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1" }),
  })).json();
  const play = async (move, revision) => (await (await mcp(rotated, "play_move",
    { board_id: board.id, move, expected_revision: revision })).json()).result?.structuredContent;

  // Off by default: a board write asks.
  for (const scope of ["board-write", "study-content", "destructive"]) {
    assert.equal(await evaluate(`document.querySelector('.mcp-scope[data-scope="${scope}"]').checked`), false, scope);
  }
  assert.equal((await play("e4", 1)).code, "approval_required");

  // Allowed: the same write goes through, and the box says so after a reload.
  await toggle('.mcp-scope[data-scope="board-write"]');
  await waitFor(async () => (await config()).auto_approve.includes("board-write"), "board-write was not stored");
  const applied = await play("e4", 1);
  assert.equal(applied.ok, true, "a granted board write still asked: " + JSON.stringify(applied));
  assert.deepEqual((await config()).auto_approve, ["board-write"], "another scope came with it");
  await evaluate("location.reload()");
  await view("settings");
  await waitFor(() => evaluate('document.querySelector(\'.mcp-scope[data-scope="board-write"]\')?.checked === true'), "the stored scope is not shown after a reload");

  // Taken back: writes ask again.
  await toggle('.mcp-scope[data-scope="board-write"]');
  await waitFor(async () => (await config()).auto_approve.length === 0, "board-write was not taken back");
  assert.equal((await play("e5", 2)).code, "approval_required");

  // Two boxes ticked before the first write returns: both are kept.
  await toggle('.mcp-scope[data-scope="board-write"]');
  await toggle('.mcp-scope[data-scope="study-content"]');
  await waitFor(async () => (await config()).auto_approve.length === 2, "a quick second tick lost the first");
  assert.deepEqual((await config()).auto_approve, ["board-write", "study-content"]);
  await waitFor(() => evaluate('[...document.querySelectorAll(".mcp-scope")].filter(box => box.checked).length === 2'), "the boxes do not show both scopes");
  await toggle('.mcp-scope[data-scope="board-write"]');
  await toggle('.mcp-scope[data-scope="study-content"]');
  await waitFor(async () => (await config()).auto_approve.length === 0, "the two scopes were not taken back");

  // The card is reachable from the keyboard and reads in Spanish.
  await evaluate('document.querySelector(".mcp-rotate").focus()');
  assert.ok(await evaluate('document.activeElement?.classList.contains("mcp-rotate")'), "Rotate cannot take focus");
  const language = '.settings-card.general select';
  await evaluate(`(() => { const s = document.querySelector(${JSON.stringify(language)}); s.value = "es"; s.dispatchEvent(new Event("change", { bubbles: true })); })()`);
  await waitFor(() => evaluate('document.querySelector(".settings-mcp h3")?.textContent.trim() === "MCP (agentes)"'), "the MCP card is not in Spanish");
  assert.equal(await evaluate('document.querySelector(".mcp-rotate").textContent.trim()'), "Renovar");
  await evaluate(`(() => { const s = document.querySelector(${JSON.stringify(language)}); s.value = "en"; s.dispatchEvent(new Event("change", { bubbles: true })); })()`);
  await waitFor(() => evaluate('document.querySelector(".settings-mcp h3")?.textContent.trim() === "MCP (agents)"'), "English did not come back");
  console.log("RBC_MCP_SETTINGS_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_MCP_SETTINGS_FAIL");
  process.exitCode = 1;
});
