#![allow(dead_code)]
//! A scriptable OpenAI-compatible endpoint, on localhost, in-process.
//!
//! The provider adapter is only really tested when something speaks HTTP at it:
//! a canned `CompletionResponse` proves the parsing helpers, not the wire. This
//! server answers `/v1/chat` (and any other path) with whatever a test scripts —
//! JSON, a chunked SSE stream, a 429, a 500, or nothing at all — and records the
//! request bodies so a test can assert what was actually sent.
//!
//! Nothing here touches the network beyond `127.0.0.1`, and the port is chosen
//! by the OS, so suites can run concurrently.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// One scripted reply.
#[derive(Debug, Clone)]
pub enum Reply {
    /// A JSON body with 200.
    Json(String),
    /// A 200 that promises more JSON than it sends, then closes.
    CutJson(String),
    /// A JSON body with a chosen status.
    Status(u16, String),
    /// A chunked `text/event-stream` body: these `data:` payloads, then `[DONE]`.
    Sse(Vec<String>),
    /// [`Reply::Sse`] with a wait before the status line and before each frame.
    SlowSse {
        frames: Vec<String>,
        before: Duration,
        gap: Duration,
    },
    /// [`Reply::Sse`] whose connection dies before the terminator.
    BrokenSse(Vec<String>),
    /// This raw event-stream text, then an open, silent socket.
    Stalled(String),
    /// Accept the request and never answer, so the client's timeout fires.
    Hang,
    /// Accept the request and close the socket without a response.
    Drop,
}

impl Reply {
    /// A completion whose content is `content`.
    pub fn content(content: &str) -> Self {
        Self::Json(format!(
            r#"{{"id":"mock","choices":[{{"message":{{"content":{}}},"finish_reason":"stop"}}],"usage":{{"prompt_tokens":10,"completion_tokens":2}}}}"#,
            serde_json::to_string(content).expect("json")
        ))
    }

    /// A completion that also carries reasoning.
    pub fn content_with_reasoning(content: &str, reasoning: &str) -> Self {
        Self::Json(format!(
            r#"{{"id":"mock","choices":[{{"message":{{"content":{},"reasoning_content":{}}},"finish_reason":"stop"}}],"usage":{{"prompt_tokens":10,"completion_tokens":5}}}}"#,
            serde_json::to_string(content).expect("json"),
            serde_json::to_string(reasoning).expect("json")
        ))
    }

    /// A 429 with a provider-shaped error body.
    pub fn rate_limited() -> Self {
        Self::Status(
            429,
            r#"{"error":{"message":"slow down","type":"rate_limit_exceeded"}}"#.to_string(),
        )
    }

    /// A completion that asks for a tool call.
    pub fn tool_call(name: &str, arguments: serde_json::Value) -> Self {
        Self::Json(format!(
            r#"{{"id":"mock","choices":[{{"message":{{"content":null,"tool_calls":[{{"id":"call_1","type":"function","function":{{"name":{},"arguments":{}}}}}]}},"finish_reason":"tool_calls"}}],"usage":{{"prompt_tokens":10,"completion_tokens":4}}}}"#,
            serde_json::to_string(name).expect("json"),
            serde_json::to_string(&arguments.to_string()).expect("json")
        ))
    }

    /// An SSE stream that delivers `content` in `deltas`, then a usage frame.
    pub fn stream(content: &str, deltas: usize) -> Self {
        let mut frames = Vec::new();
        let chunk = (content.len() / deltas.max(1)).max(1);
        let mut rest = content;
        while !rest.is_empty() {
            let take = chunk.min(rest.len());
            let (head, tail) = rest.split_at(take);
            frames.push(format!(
                r#"{{"id":"mock","choices":[{{"index":0,"delta":{{"content":{}}}}}]}}"#,
                serde_json::to_string(head).expect("json")
            ));
            rest = tail;
        }
        frames.push(
            r#"{"id":"mock","choices":[],"usage":{"prompt_tokens":12,"completion_tokens":4}}"#
                .to_string(),
        );
        Self::Sse(frames)
    }
}

/// A request the server received.
#[derive(Debug, Clone)]
pub struct Recorded {
    pub path: String,
    pub body: String,
    /// Header names and values, lowercased names, in the order sent.
    #[allow(dead_code)]
    pub headers: Vec<(String, String)>,
}

impl Recorded {
    /// One header's value, if it was sent.
    ///
    /// Only the security tests read headers; the others compare bodies, and a
    /// dead-code warning per binary would be noise.
    #[allow(dead_code)]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// The scripted server.
pub struct MockServer {
    port: u16,
    requests: Arc<Mutex<Vec<Recorded>>>,
}

impl MockServer {
    /// Start a server that answers with `replies` in order, then repeats the last.
    pub fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&requests);
        std::thread::spawn(move || {
            for (index, stream) in listener.incoming().enumerate() {
                let Ok(stream) = stream else { break };
                // Past the end of the script, the last reply repeats.
                let reply = replies
                    .get(index.min(replies.len().saturating_sub(1)))
                    .cloned()
                    .unwrap_or(Reply::Drop);
                let seen = Arc::clone(&seen);
                std::thread::spawn(move || {
                    serve(stream, reply, seen);
                });
            }
        });
        Self { port, requests }
    }

    /// The URL an `OpenAiProvider` should be pointed at.
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/v1/chat", self.port)
    }

    /// What the server has been asked so far.
    pub fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().expect("requests").clone()
    }

    /// How many requests arrived.
    pub fn count(&self) -> usize {
        self.requests.lock().expect("requests").len()
    }
}

fn serve(mut stream: TcpStream, reply: Reply, seen: Arc<Mutex<Vec<Recorded>>>) {
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    seen.lock().expect("requests").push(request);

    match reply {
        Reply::Drop => {}
        Reply::Hang => {
            // Hold the connection open until the client gives up. The write
            // never happens, so the client's own timeout decides.
            std::thread::sleep(Duration::from_secs(30));
        }
        Reply::Json(body) => write_json(&mut stream, 200, body.len(), &body),
        Reply::CutJson(body) => write_json(&mut stream, 200, body.len() + 100, &body),
        Reply::Status(code, body) => write_json(&mut stream, code, body.len(), &body),
        // A real model trickles; the pause makes sure nothing in the client
        // depends on the whole body arriving at once.
        Reply::Sse(frames) => {
            let _ = write_sse(&mut stream, &frames, Duration::from_millis(2), true);
        }
        Reply::SlowSse {
            frames,
            before,
            gap,
        } => {
            std::thread::sleep(before);
            let _ = write_sse(&mut stream, &frames, gap, true);
        }
        Reply::BrokenSse(frames) => {
            let _ = write_sse(&mut stream, &frames, Duration::ZERO, false);
        }
        Reply::Stalled(text) => {
            let _ = stream.write_all(SSE_HEAD);
            let _ = write_chunk(&mut stream, &text);
            // The client hangs up first; the bound only frees the thread.
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let _ = stream.read(&mut [0]);
        }
    }
}

const SSE_HEAD: &[u8] = b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\
transfer-encoding: chunked\r\nconnection: close\r\n\r\n";

fn write_sse(
    stream: &mut TcpStream,
    frames: &[String],
    gap: Duration,
    complete: bool,
) -> std::io::Result<()> {
    stream.write_all(SSE_HEAD)?;
    for frame in frames {
        std::thread::sleep(gap);
        write_chunk(stream, &format!("data: {frame}\n\n"))?;
    }
    if complete {
        write_chunk(stream, "data: [DONE]\n\n")?;
        stream.write_all(b"0\r\n\r\n")?;
    }
    stream.flush()
}

fn write_chunk(stream: &mut TcpStream, text: &str) -> std::io::Result<()> {
    write!(stream, "{:x}\r\n{text}\r\n", text.len())?;
    stream.flush()
}

fn read_request(stream: &mut TcpStream) -> Option<Recorded> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line).ok()?;
    let path = request_line.split_whitespace().nth(1)?.to_string();

    let mut length = 0usize;
    let mut headers = Vec::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).ok()? == 0 {
            break;
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim().to_string();
            if name == "content-length" {
                length = value.parse().unwrap_or(0);
            }
            headers.push((name, value));
        }
    }
    let mut body = vec![0u8; length];
    if length > 0 {
        reader.read_exact(&mut body).ok()?;
    }
    Some(Recorded {
        path,
        body: String::from_utf8_lossy(&body).to_string(),
        headers,
    })
}

fn write_json(stream: &mut TcpStream, status: u16, length: usize, body: &str) {
    let head = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n\
         content-length: {length}\r\nconnection: close\r\n\r\n"
    );
    if stream.write_all(head.as_bytes()).is_ok() {
        let _ = stream.write_all(body.as_bytes());
        let _ = stream.flush();
    }
}
