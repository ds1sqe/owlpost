//! The shared Codex server of one Codex home, through its control socket
//! (JSON-RPC in WebSocket text frames over a Unix socket).
//!
//! The server keeps a thread loaded after its TUI is gone and runs queued
//! input on it, so a lane's old thread can keep working with no pane.
//! Callers pass the lane's recorded home and thread; nothing here picks a
//! thread by itself.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

use super::error::{Error, Result};
use crate::util;

pub struct Server {
    sock: UnixStream,
    buf: Vec<u8>,
    calls: u64,
}

pub struct Thread {
    pub cwd: String,
    pub parent: Option<String>,
    /// Status of the last turn; `-` when there is none.
    pub status: String,
    last_turn: Option<String>,
    queued: Vec<String>,
}

impl Thread {
    pub fn queued(&self) -> usize {
        self.queued.len()
    }
}

/// Another top-level thread loaded in the same working directory.
pub struct Other {
    pub id: String,
    pub status: String,
    pub queued: usize,
}

impl Other {
    /// It would race a worker started in the same directory.
    pub fn working(&self) -> bool {
        self.status == "inProgress" || self.queued > 0
    }
}

impl Server {
    /// `NoServer` when nothing listens for that home: there is no thread
    /// to act on.
    pub fn connect(home: &Path) -> Result<Server> {
        let path = home
            .join("app-server-control")
            .join("app-server-control.sock");
        let mut sock = UnixStream::connect(path).map_err(|_| Error::NoServer)?;
        sock.set_read_timeout(Some(Duration::from_secs(20)))?;
        sock.write_all(
            b"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
              Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
        )?;
        let mut server = Server {
            sock,
            buf: Vec::new(),
            calls: 0,
        };
        // The reply's headers end at the first blank line; frames may
        // already follow in the same read.
        let end = loop {
            if let Some(i) = server.buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
            server.fill()?;
        };
        server.buf.drain(..end);
        server.call(
            "initialize",
            json!({"clientInfo": {"name": "owl", "version": env!("CARGO_PKG_VERSION")}, "capabilities": {"experimentalApi": true}}),
        )?;
        server.send(&json!({"method": "initialized"}))?;
        Ok(server)
    }

    fn fill(&mut self) -> Result<()> {
        let mut chunk = [0u8; 65536];
        let n = self.sock.read(&mut chunk)?;
        if n == 0 {
            return Err(Error::Failed(
                "the Codex server closed the connection".into(),
            ));
        }
        self.buf.extend_from_slice(&chunk[..n]);
        Ok(())
    }

    fn take(&mut self, n: usize) -> Result<Vec<u8>> {
        while self.buf.len() < n {
            self.fill()?;
        }
        Ok(self.buf.drain(..n).collect())
    }

    /// The next whole text message, skipping control and binary frames.
    fn frame(&mut self) -> Result<Value> {
        let (mut message, mut text) = (Vec::new(), false);
        loop {
            let head = self.take(2)?;
            let (fin, opcode, masked) = (head[0] & 0x80 != 0, head[0] & 0x0f, head[1] & 0x80 != 0);
            let mut len = u64::from(head[1] & 0x7f);
            if len == 126 {
                let b = self.take(2)?;
                len = u64::from(u16::from_be_bytes([b[0], b[1]]));
            } else if len == 127 {
                let mut b = [0u8; 8];
                b.copy_from_slice(&self.take(8)?);
                len = u64::from_be_bytes(b);
            }
            let key = if masked { self.take(4)? } else { Vec::new() };
            let mut data = self.take(len as usize)?;
            if masked {
                data.iter_mut()
                    .enumerate()
                    .for_each(|(i, b)| *b ^= key[i % 4]);
            }
            match opcode {
                0 => message.extend(data),
                1 | 2 => {
                    text = opcode == 1;
                    message = data;
                }
                _ => continue, // ping, pong, close
            }
            if !fin {
                continue;
            }
            if text {
                return serde_json::from_slice(&message)
                    .map_err(|e| Error::Failed(format!("bad JSON from the Codex server: {e}")));
            }
            message.clear();
        }
    }

    fn send(&mut self, value: &Value) -> Result<()> {
        let data = value.to_string().into_bytes();
        let key: [u8; 4] = util::random()?;
        let mut frame = vec![0x81];
        match data.len() {
            n if n < 126 => frame.push(0x80 | n as u8),
            n if n < 65536 => {
                frame.push(0x80 | 126);
                frame.extend((n as u16).to_be_bytes());
            }
            n => {
                frame.push(0x80 | 127);
                frame.extend((n as u64).to_be_bytes());
            }
        }
        frame.extend(key);
        frame.extend(data.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
        Ok(self.sock.write_all(&frame)?)
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.calls += 1;
        self.send(&json!({"id": self.calls, "method": method, "params": params}))?;
        loop {
            let mut reply = self.frame()?;
            if reply["id"].as_u64() != Some(self.calls) {
                continue; // a notification, or a reply to an older call
            }
            if let Some(error) = reply.get("error") {
                return Err(Error::Rpc(
                    error["message"].as_str().unwrap_or("rpc error").to_string(),
                ));
            }
            return Ok(reply["result"].take());
        }
    }

    /// Ids of the threads the server has loaded.
    pub fn loaded(&mut self) -> Result<Vec<String>> {
        let reply = self.call("thread/loaded/list", json!({}))?;
        Ok(strings(&reply["data"], |v| v.as_str()))
    }

    pub fn info(&mut self, thread: &str) -> Result<Thread> {
        let (t, last) = match self.call(
            "thread/read",
            json!({"threadId": thread, "includeTurns": true}),
        ) {
            Ok(reply) => {
                let last = reply["thread"]["turns"]
                    .as_array()
                    .and_then(|turns| turns.last())
                    .cloned();
                (reply["thread"].clone(), last.unwrap_or(Value::Null))
            }
            // Ephemeral threads and some kinds refuse includeTurns.
            Err(Error::Rpc(_)) => (
                self.call("thread/read", json!({"threadId": thread}))?["thread"].clone(),
                Value::Null,
            ),
            Err(e) => return Err(e),
        };
        let queue = self.call("thread/queue/list", json!({"threadId": thread}))?;
        Ok(Thread {
            cwd: t["cwd"].as_str().unwrap_or("").to_string(),
            parent: t["parentThreadId"].as_str().map(String::from),
            status: last["status"].as_str().unwrap_or("-").to_string(),
            last_turn: last["id"].as_str().map(String::from),
            queued: strings(&queue["data"], |q| q["id"].as_str()),
        })
    }
}

fn strings<'a>(list: &'a Value, pick: impl Fn(&'a Value) -> Option<&'a str>) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(pick)
        .map(String::from)
        .collect()
}

fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Other loaded top-level threads whose working directory is `cwd`,
/// leaving out `keep` (pass `-` to keep none out).
pub fn others(home: &Path, cwd: &Path, keep: &str) -> Result<Vec<Other>> {
    let mut server = Server::connect(home)?;
    let cwd = real(cwd);
    let mut found = Vec::new();
    for id in server.loaded()? {
        if id == keep {
            continue;
        }
        let thread = match server.info(&id) {
            Ok(thread) => thread,
            Err(Error::Rpc(_)) => continue,
            Err(e) => return Err(e),
        };
        // Subagents belong to their parent thread, never a second worker.
        if thread.parent.is_some() || real(Path::new(&thread.cwd)) != cwd {
            continue;
        }
        found.push(Other {
            queued: thread.queued(),
            status: thread.status,
            id,
        });
    }
    Ok(found)
}

/// A Codex app server of our own, over stdio: for what needs no thread
/// (hooks, config), so it works whether or not a shared server runs. It
/// ends when this value is dropped.
pub struct Local {
    child: Child,
    input: ChildStdin,
    /// Lines from the server, read on a thread of their own so that a
    /// server that stops answering cannot hold owl.
    lines: mpsc::Receiver<String>,
    calls: u64,
}

impl Local {
    pub fn start(home: &Path) -> Result<Local> {
        let codex = std::env::var("OWL_CODEX_BIN").unwrap_or_else(|_| "codex".into());
        let mut child = Command::new(&codex)
            .args(["app-server", "--listen", "stdio://"])
            .env("CODEX_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Error::Failed(format!("could not run {codex} app-server: {e}")))?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let (Some(input), Some(output)) = (input, output) else {
            return Err(Error::Failed("no pipe to the Codex app server".into()));
        };
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut local = Local {
            child,
            input,
            lines,
            calls: 0,
        };
        local.call(
            "initialize",
            json!({"clientInfo": {"name": "owl", "version": env!("CARGO_PKG_VERSION")}}),
        )?;
        writeln!(local.input, "{}", json!({"method": "initialized"}))?;
        Ok(local)
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.calls += 1;
        let request = json!({"id": self.calls, "method": method, "params": params});
        writeln!(self.input, "{request}")?;
        loop {
            let line = match self.lines.recv_timeout(Duration::from_secs(20)) {
                Ok(line) => line,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    return Err(Error::Failed(format!(
                        "the Codex app server did not answer {method} within 20 s"
                    )));
                }
                Err(_) => return Err(Error::Failed("the Codex app server ended".into())),
            };
            let Ok(mut reply) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            // Only a reply has an id and no method; a request from the
            // server may carry an id too.
            if reply.get("method").is_some() || reply["id"].as_u64() != Some(self.calls) {
                continue;
            }
            if let Some(error) = reply.get("error") {
                return Err(Error::Rpc(
                    error["message"].as_str().unwrap_or("rpc error").to_string(),
                ));
            }
            return Ok(reply["result"].take());
        }
    }

    /// Set one key of the home's `config.toml` the way Codex itself does;
    /// `null` takes it out.
    pub fn write(&mut self, key: &str, value: Value) -> Result<()> {
        self.call(
            "config/batchWrite",
            json!({"edits": [{"keyPath": key, "value": value, "mergeStrategy": "upsert"}]}),
        )
        .map(drop)
    }
}

impl Drop for Local {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// End a thread: clear its queue, interrupt a running turn, archive it.
/// Returns what it did, one line each.
pub fn stop(home: &Path, thread: &str) -> Result<Vec<String>> {
    let mut server = Server::connect(home)?;
    let info = server.info(thread)?;
    let mut did = Vec::new();
    for id in &info.queued {
        server.call(
            "thread/queue/delete",
            json!({"threadId": thread, "queuedSubmissionId": id}),
        )?;
        did.push(format!("deleted queued {id}"));
    }
    if info.status == "inProgress"
        && let Some(turn) = &info.last_turn
    {
        server.call(
            "turn/interrupt",
            json!({"threadId": thread, "turnId": turn}),
        )?;
        did.push(format!("interrupted {turn}"));
    }
    server.call("thread/archive", json!({"threadId": thread}))?;
    did.push(format!("archived Codex thread {thread}"));
    Ok(did)
}
