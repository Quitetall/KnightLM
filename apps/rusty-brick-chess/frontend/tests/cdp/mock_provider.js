// An OpenAI-compatible chat endpoint for suites that script the model's side of
// a conversation themselves. The SSE framing, the usage line and [DONE] live here;
// each suite says only what its model answers.
const http = require("node:http");

// The stream for one request. Nothing is written until the first call.
function sse(res) {
  const write = data => {
    if (!res.headersSent) {
      res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache", connection: "keep-alive" });
    }
    res.write("data: " + JSON.stringify(data) + "\n\n");
  };
  const delta = value => write({ id: "mock", choices: [{ index: 0, delta: value }] });
  const say = {
    delta,
    text: content => delta({ content }),
    reasoning: content => delta({ reasoning_content: content }),
    toolCall: (name, args, id = "call_1") => delta({ tool_calls: [{ index: 0, id, function: { name, arguments: JSON.stringify(args) } }] }),
    // Ends the turn; `usage` is [prompt tokens, completion tokens].
    end: (reason = "stop", usage) => {
      write({ id: "mock", choices: [{ index: 0, delta: {}, finish_reason: reason }] });
      if (usage) write({ id: "mock", choices: [], usage: { prompt_tokens: usage[0], completion_tokens: usage[1] } });
      res.end("data: [DONE]\n\n");
    },
    // A whole answer that is not a stream: an error, a model list, a completion.
    json: (status, body) => {
      const text = JSON.stringify(body);
      res.writeHead(status, { "content-type": "application/json", "content-length": Buffer.byteLength(text) });
      res.end(text);
    },
    // Sends `text` a word at a time, `delay` ms apart, and then ends the turn.
    words: (text, delay, usage) => {
      const words = text.split(" ");
      const next = () => {
        if (res.destroyed) return;
        if (!words.length) return say.end("stop", usage);
        say.text(words.shift() + " ");
        setTimeout(next, delay);
      };
      next();
    },
    onClose: listener => res.on("close", listener),
  };
  return say;
}

// Serves `reply(say, request)` on `port` (0 for any free one) while `test(port)`
// runs. `request` holds the parsed body, its messages, the last user message and
// whether a tool result has come back.
async function withProvider(port, reply, test) {
  const server = http.createServer((req, res) => {
    let body = "";
    req.on("data", chunk => (body += chunk));
    req.on("end", () => {
      let payload = {};
      try { payload = JSON.parse(body || "{}"); } catch {}
      const messages = payload.messages || [];
      reply(sse(res), {
        url: req.url,
        payload,
        messages,
        user: ([...messages].reverse().find(message => message.role === "user") || {}).content || "",
        sawTool: messages.some(message => message.role === "tool"),
      });
    });
  });
  server.listen(port, "127.0.0.1");
  await new Promise((resolve, reject) => server.once("listening", resolve).once("error", reject));
  try {
    return await test(server.address().port);
  } finally {
    server.closeAllConnections();
    server.close();
  }
}

// The plain turn the assistant suites share: one list_boards round when the
// person mentions a board, then a short reply a word at a time.
function plainTurn(say, { user, sawTool }, delay = 400) {
  if (/board/i.test(user) && !sawTool) {
    say.toolCall("list_boards", {});
    say.end("tool_calls", [5, 2]);
    return;
  }
  say.words(sawTool ? "there are boards here" : "the position is equal and quiet", delay, sawTool ? [11, 4] : [9, 6]);
}

module.exports = { withProvider, plainTurn };
