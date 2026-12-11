const { spawn } = require("node:child_process");
const { once } = require("node:events");
const { mkdtempSync, readFileSync, rmSync, writeFileSync } = require("node:fs");
const { createServer } = require("node:net");
const { tmpdir } = require("node:os");
const { join } = require("node:path");

const base = process.env.RBC_CDP_URL || "http://127.0.0.1:8090/";
const sleep = (ms) => new Promise(resolve => setTimeout(resolve, ms));

async function waitFor(check, label, timeout = 45000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    try { if (await check()) return; } catch (error) {
      if (!error.message.startsWith("Runtime.evaluate failed")) throw error;
    }
    await sleep(100);
  }
  throw new Error(label);
}

// A port nobody is listening on, for a suite that starts its own server.
const freePort = () => new Promise((resolve, reject) => {
  const probe = createServer().on("error", reject).listen(0, "127.0.0.1", () => {
    const { port } = probe.address();
    probe.close(() => resolve(port));
  });
});

// An app server of the suite's own, with a fresh database, for a check that needs
// settings the shared one cannot have.
async function withServer(env, test) {
  const port = await freePort();
  const url = `http://127.0.0.1:${port}/`;
  const folder = mkdtempSync(join(tmpdir(), "rbc-server-"));
  const bin = process.env.RBC_BIN || join(__dirname, "../../../target/debug/rusty-brick-chess");
  const server = spawn(bin, [], { stdio: "ignore", env: {
    ...process.env, RBC_ADDR: `127.0.0.1:${port}`, RBC_DB: join(folder, "rbc.db"), RBC_DATA: join(folder, "data"),
    RBC_STATIC: process.env.RBC_STATIC || join(__dirname, "../../public"), ...env,
  } });
  try {
    await waitFor(async () => {
      if (server.exitCode !== null) throw new Error("the app server exited with " + server.exitCode);
      try { return (await fetch(url + "api/health", { signal: AbortSignal.timeout(1000) })).ok; } catch { return false; }
    }, "the app server did not start");
    return await test(url);
  } finally {
    if (server.exitCode === null && server.signalCode === null) {
      const exited = once(server, "exit");
      if (server.kill()) await exited;
    }
    rmSync(folder, { recursive: true, force: true });
  }
}

async function withBrowser(test, { url = base, width = 1400, height = 900 } = {}) {
  const profile = mkdtempSync(join(tmpdir(), "rbc-cdp-"));
  const browser = spawn("google-chrome", [
    "--headless=new", "--disable-gpu", "--no-sandbox", "--remote-debugging-port=0",
    "--remote-allow-origins=*", `--window-size=${width},${height}`, "--user-data-dir=" + profile, url,
  ], { stdio: "ignore" });
  let ws;
  try {
    let target;
    await waitFor(async () => {
      try {
        const [port] = readFileSync(join(profile, "DevToolsActivePort"), "utf8").split("\n");
        const response = await fetch("http://127.0.0.1:" + port + "/json/list", { signal: AbortSignal.timeout(1000) });
        target = (await response.json()).find(page => page.type === "page" && page.url === url);
        return !!target;
      } catch { return false; }
    }, "browser did not open the app");
    ws = new WebSocket(target.webSocketDebuggerUrl);
    await once(ws, "open");
    let id = 0;
    const pending = new Map();
    const listeners = [];
    ws.onmessage = ({ data }) => {
      const message = JSON.parse(data);
      if (message.id) pending.get(message.id)?.(message);
      else for (const [method, listener] of listeners) if (method === message.method) listener(message.params);
    };
    // Calls `listener` with each CDP event named `method`; its domain must be enabled.
    const on = (method, listener) => listeners.push([method, listener]);
    const command = (method, params = {}) => new Promise((resolve, reject) => {
      const request = ++id;
      const timer = setTimeout(() => {
        pending.delete(request);
        reject(new Error(method + " timed out"));
      }, 30000);
      pending.set(request, (reply) => {
        clearTimeout(timer);
        pending.delete(request);
        if (reply.error || reply.result?.exceptionDetails) {
          const detail = reply.error?.message || reply.result.exceptionDetails.exception?.description || reply.result.exceptionDetails.text;
          reject(new Error(method + " failed: " + detail));
        }
        else resolve(reply.result);
      });
      ws.send(JSON.stringify({ id: request, method, params }));
    });
    const evaluate = async (expression) => (await command("Runtime.evaluate", {
      expression, returnByValue: true, awaitPromise: true,
    })).result.value;
    const click = async selector => {
      if (!await evaluate(`(() => {const item = document.querySelector(${JSON.stringify(selector)}); if (!item) return false; item.click(); return true;})()`)) {
        throw new Error("missing control: " + selector);
      }
    };
    const clickText = async (selector, text) => {
      const found = await evaluate(`(() => {
        const button = [...document.querySelectorAll(${JSON.stringify(selector)})].find(item => item.textContent.trim() === ${JSON.stringify(text)});
        if (!button || button.disabled) return false;
        button.click();
        return true;
      })()`);
      if (!found) throw new Error("missing enabled control: " + text);
    };
    // Waits for the control to be there and enabled, then clicks it.
    const press = async (selector, text) => {
      await waitFor(() => evaluate(`[...document.querySelectorAll(${JSON.stringify(selector)})]
        .some(item => item.textContent.trim() === ${JSON.stringify(text)} && !item.disabled)`), "control not ready: " + text);
      await clickText(selector, text);
    };
    const setField = (selector, value, event = "input") => evaluate(`(() => {
      const field = document.querySelector(${JSON.stringify(selector)});
      if (!field) throw new Error(${JSON.stringify("field missing: " + selector)});
      field.value = ${JSON.stringify(value)};
      field.dispatchEvent(new Event(${JSON.stringify(event)}, {bubbles:true}));
    })()`);
    const view = async name => waitFor(
      () => evaluate(`document.querySelector("main")?.dataset.view === ${JSON.stringify(name)}`),
      "view did not open: " + name,
    );
    const destination = name => click(`[data-destination="${name}"]`);
    // A view through its hub, the way a person gets there.
    const open = async (group, name) => {
      await destination(group);
      await waitFor(() => evaluate(`!!document.querySelector('[data-open-view="${name}"]')`), "no way to open " + name);
      await click(`[data-open-view="${name}"]`);
      await view(name);
    };
    const squareCenter = async (scope, name) => {
      const point = await evaluate(`(() => {
        const square = document.querySelector(${JSON.stringify(`${scope} [data-square="${name}"]`)});
        if (!square) return null;
        square.scrollIntoView({block: "nearest"});
        const r = square.getBoundingClientRect();
        return {x: r.left + r.width / 2, y: r.top + r.height / 2};
      })()`);
      if (!point) throw new Error(`missing square: ${scope} ${name}`);
      return point;
    };
    // A real left click on a board square, as a mouse makes it.
    const clickSquare = async (scope, name) => {
      const point = await squareCenter(scope, name);
      for (const type of ["mousePressed", "mouseReleased"]) {
        await command("Input.dispatchMouseEvent", { type, ...point, button: "left", clickCount: 1 });
      }
    };
    // A mouse drag between two board squares; with the right button it draws.
    const drag = async (scope, from, to, { button = "left", modifiers = 0 } = {}) => {
      const a = await squareCenter(scope, from), b = await squareCenter(scope, to);
      const buttons = button === "right" ? 2 : 1;
      await command("Input.dispatchMouseEvent", { type: "mousePressed", ...a, button, buttons, clickCount: 1, modifiers });
      for (const step of [0.5, 1]) {
        await command("Input.dispatchMouseEvent", {
          type: "mouseMoved", x: a.x + (b.x - a.x) * step, y: a.y + (b.y - a.y) * step, button, buttons, modifiers,
        });
      }
      await command("Input.dispatchMouseEvent", { type: "mouseReleased", ...b, button, buttons: 0, clickCount: 1, modifiers });
    };
    // Records each fetch the page makes to `route`, written as the server's router
    // writes it, with a method in front to watch only that one: "PUT /api/settings",
    // "/api/ai/sessions/{id}/send". It keeps the request body and the answer, parsed
    // as JSON when they are, and stays across reloads.
    const watchFetch = async route => {
      const source = `(() => {
        (window.rbcWatched ||= []).push(${JSON.stringify(route)});
        if (window.rbcFetched) return;
        window.rbcFetched = [];
        window.rbcHolds = {};
        const parse = text => { try { return JSON.parse(text); } catch { return text; } };
        const matches = (route, method, path) => {
          const [verb, pattern] = route.includes(" ") ? route.split(" ") : [method, route];
          const want = pattern.split("/"), have = path.split("/");
          return verb === method && want.length === have.length && want.every((part, i) => part.startsWith("{") || part === have[i]);
        };
        const original = window.fetch.bind(window);
        window.fetch = async (...args) => {
          const path = new URL(args[0] instanceof Request ? args[0].url : String(args[0]), location.href).pathname;
          const method = (args[1]?.method || (args[0] instanceof Request ? args[0].method : "GET")).toUpperCase();
          const route = window.rbcWatched.find(watched => matches(watched, method, path));
          if (!route) return original(...args);
          const request = new Request(...args);
          const entry = {route, path, method, request: parse(await request.clone().text())};
          window.rbcFetched.push(entry);
          const response = await original(request);
          entry.status = response.status;
          response.clone().text().then(text => { entry.response = parse(text); });
          if (window.rbcHolds[route] === true) {
            entry.held = true;
            await new Promise(resolve => { window.rbcHolds[route] = resolve; });
            entry.held = false;
          }
          return response;
        };
      })()`;
      await command("Page.enable");
      await command("Page.addScriptToEvaluateOnNewDocument", { source });
      await evaluate(source);
    };
    const fetched = route => evaluate(`(window.rbcFetched || []).filter(entry => entry.route === ${JSON.stringify(route)})`);
    // The next answer to a watched route reaches the page only at release(route),
    // so a suite can act while the server's answer is on its way.
    const hold = route => evaluate(`(() => {
      if (!window.rbcWatched?.includes(${JSON.stringify(route)})) throw new Error("hold of an unwatched route: " + ${JSON.stringify(route)});
      window.rbcHolds[${JSON.stringify(route)}] = true;
    })()`);
    const release = route => evaluate(`(() => {
      const resolve = window.rbcHolds?.[${JSON.stringify(route)}];
      if (typeof resolve !== "function") throw new Error("no answer is held for " + ${JSON.stringify(route)});
      delete window.rbcHolds[${JSON.stringify(route)}];
      resolve();
    })()`);
    const screenshot = async name => {
      const evidence = process.env.RBC_CDP_EVIDENCE;
      if (!evidence) return;
      const { data } = await command("Page.captureScreenshot", { format:"png" });
      writeFileSync(join(evidence, name + ".png"), Buffer.from(data, "base64"));
    };
    // A page that panicked stays painted but is dead. The panic hook logs before it
    // puts up #crash-notice, and a reload takes the notice away but not the log.
    // Runtime.enable also reports what the page logged before it.
    let panic;
    on("Runtime.consoleAPICalled", ({ type, args }) => {
      const text = args[0]?.value;
      if (type === "error" && typeof text === "string" && text.startsWith("panicked at")) panic ??= text.split("\n\nStack:")[0];
    });
    await command("Runtime.enable");
    await test({
      base: url, command, on, evaluate, click, clickText, press, setField, view, destination, open,
      squareCenter, clickSquare, drag, watchFetch, fetched, hold, release, screenshot,
    });
    // The page's events arrive before this answer, so a late panic is in by then.
    await evaluate("0");
    if (panic) throw new Error("the app panicked during the suite: " + panic);
  } finally {
    ws?.close();
    if (browser.exitCode === null && browser.signalCode === null) {
      const exited = once(browser, "exit");
      if (browser.kill()) await exited;
    }
    rmSync(profile, { recursive: true, force: true });
  }
}

module.exports = { withBrowser, withServer, waitFor };
