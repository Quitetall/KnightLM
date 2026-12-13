// RBCUI-AN-03. Verify node-scoped annotations using actual board gestures.
const { withBrowser, waitFor } = require("./browser");

withBrowser(async ({ command, evaluate, click, clickText, setField, view, open, drag }) => {
  await view("home");
  const game = await evaluate(`(async () => {
    const pgn = '[White "Annotated"]\\n[Black "Opponent"]\\n[Result "*"]\\n\\n1. e4 (1. d4 d5) e5 *';
    const response = await fetch("/api/games", {
      method:"POST", headers:{"content-type":"application/json"}, body:JSON.stringify({pgn}),
    });
    return (await response.json()).imported?.[0];
  })()`);
  if (!game) throw new Error("could not seed annotation fixture");
  await open("workbench", "database");
  await click(".lib-search button");
  await waitFor(() => evaluate(`!!document.querySelector('[data-game-id="${game}"]')`), "annotation game missing");
  await click(`[data-game-id="${game}"]`);
  await view("analysis");
  await click('[data-analysis-view="detailed"]');

  const selectNode = async san => {
    await waitFor(() => evaluate(`(() => {
      const node = [...document.querySelectorAll(".tree .tnode")].find(item => item.textContent.includes(${JSON.stringify(san)}));
      if (!node) return false;
      node.click();
      return true;
    })()`), "tree move missing: " + san);
  };
  const gesture = (from, to, modifiers) => drag(".recorded-board", from, to, { button: "right", modifiers });
  const annotationRows = () => evaluate(`fetch("/api/games/${game}/annotations").then(response => response.json())`);
  const comment = () => evaluate('document.querySelector(".ann-editor input")?.value');
  await selectNode("e4");
  await gesture("e2", "e4", 8);
  await gesture("e4", "e4", 1);
  await gesture("d2", "d4", 2);
  await setField(".ann-editor input", "Main line note");
  await setField(".ann-editor select", "1", "change");
  await clickText(".ann-editor button", "Save");
  await waitFor(async () => (await annotationRows()).some(row => row.comment === "Main line note"), "main annotation was not saved");
  const primary = (await annotationRows()).find(row => row.comment === "Main line note");
  const shapes = JSON.parse(primary.shapes);
  if (primary.nag !== 1 || shapes.length !== 3 ||
      !shapes.some(shape => shape.kind === "arrow" && shape.color === "red" && shape.from === "e2" && shape.to === "e4") ||
      !shapes.some(shape => shape.kind === "circle" && shape.color === "blue" && shape.square === "e4") ||
      !shapes.some(shape => shape.kind === "arrow" && shape.color === "yellow" && shape.from === "d2")) {
    throw new Error("wrong saved NAG or board shapes: " + JSON.stringify(primary));
  }
  await selectNode("d4");
  await waitFor(async () => await comment() === "", "variation inherited the main-line comment");
  await setField(".ann-editor input", "Variation note");
  await setField(".ann-editor select", "5", "change");
  await clickText(".ann-editor button", "Save");
  await waitFor(async () => (await annotationRows()).some(row => row.comment === "Variation note"), "variation annotation not saved");
  const branch = (await annotationRows()).find(row => row.comment === "Variation note");
  if (branch.path === primary.path || branch.nag !== 5) throw new Error("variation annotation overwrote the main line");

  await command("Page.reload");
  await view("analysis");
  await click('[data-analysis-view="detailed"]');
  await selectNode("e4");
  await waitFor(async () => await comment() === "Main line note" && await evaluate('document.querySelector(".recorded-board .shapes circle") !== null'), "main comment and shapes did not restore");
  await selectNode("d4");
  await waitFor(async () => await comment() === "Variation note" && !await evaluate('!!document.querySelector(".recorded-board .shapes circle")'), "variation comment or shape isolation lost after reload");
  const exported = await evaluate(`fetch("/api/games/${game}/pgn").then(response => response.text())`);
  if (!["Main line note", "Variation note", "$1", "$5", "[%cal Re2e4,Yd2d4]", "[%csl Be4]"].every(part => exported.includes(part))) {
    throw new Error("PGN export omitted saved annotations");
  }
  const reimport = await evaluate(`(async () => {
    const response = await fetch("/api/games", {
      method:"POST",headers:{"content-type":"application/json"},
      body:JSON.stringify({pgn:${JSON.stringify(exported)}}),
    });
    return (await response.json()).imported?.[0];
  })()`);
  if (!reimport) throw new Error("annotated PGN could not be reimported");
  const roundTrip = await evaluate(`fetch("/api/games/${reimport}/pgn").then(response => response.text())`);
  if (roundTrip !== exported) throw new Error("annotated PGN changed on reimport");

  // A game's own PGN commentary reads in the tree: NAG glyphs after the move
  // and the comment under it, without its clock command.
  const node = san => evaluate(`[...document.querySelectorAll(".tree .tnode")].find(item => item.textContent.includes(${JSON.stringify(san)}))?.textContent || ""`);
  const master = '[White "Commented"]\n[Black "Master"]\n[Result "*"]\n\n1. e4 $1 {Best by test [%clk 0:05:00]} e5 (1... c5 $5 {The Sicilian}) 2. Nf3 *';
  const commented = await evaluate(`(async () => {
    const response = await fetch("/api/games", {method:"POST", headers:{"content-type":"application/json"}, body:JSON.stringify({pgn:${JSON.stringify(master)}})});
    return (await response.json()).imported?.[0];
  })()`);
  await open("workbench", "database");
  await click(".lib-search button");
  await waitFor(() => evaluate(`!!document.querySelector('[data-game-id="${commented}"]')`), "commented game missing");
  await click(`[data-game-id="${commented}"]`);
  await view("analysis");
  await click('[data-analysis-view="detailed"]');
  await waitFor(async () => /e4!/.test(await node("e4")) && (await node("e4")).includes("Best by test"), "the game's NAG and comment are not in the tree");
  if ((await node("e4")).includes("%clk")) throw new Error("the clock command shows as comment text");
  await waitFor(async () => /c5!\?/.test(await node("c5")) && (await node("c5")).includes("The Sicilian"), "the variation's NAG and comment are not in the tree");

  // Pasting an annotated PGN on the board keeps the whole tree: it is stored
  // and opened, not cut to its main line.
  const pasted = '[White "Pasted"]\n[Black "Annotator"]\n[Result "*"]\n\n1. d4 {Queen pawn} d5 (1... Nf6 $1) 2. c4 *';
  const board = ".recorded-board";
  await clickText(board + " button", "Paste PGN…");
  await setField(board + " .pgn-box textarea", pasted);
  await clickText(board + " .pgn-box button", "Load PGN");
  await waitFor(() => evaluate('document.querySelector(".recorded-board .panel-title")?.textContent.includes("Pasted")'), "the pasted game did not open");
  await waitFor(async () => (await node("Nf6")).includes("Nf6!") && (await node("d4")).includes("Queen pawn"), "the pasted variation or comment was lost");
  const stored = await evaluate('fetch("/api/games?player=Pasted").then(response => response.json())');
  if (stored.total !== 1) throw new Error("the pasted game was not stored once: " + JSON.stringify(stored.total));
  console.log("RBC_ANALYSIS_ANNOTATIONS_PASS");
}).catch(error => {
  console.error(error);
  console.log("RBC_ANALYSIS_ANNOTATIONS_FAIL");
  process.exitCode = 1;
});
