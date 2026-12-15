//! Every tmux call. tmux is optional: the mailbox never needs it; lanes
//! and typed wake-ups use it when it is there.
//!
//! A `server` is `<socket path>,<server pid>`, the start of `$TMUX`. It is
//! recorded with an agent's pane, so a later call reaches that pane's
//! server whatever tmux the caller itself runs in. Empty means "the server
//! this process would use anyway".

use std::env;

use crate::util;

pub fn available() -> bool {
    util::ok("tmux", &["-V"])
}

pub fn run(server: &str, args: &[&str]) -> Option<String> {
    let socket = server.split(',').next().unwrap_or("");
    let mut full = if socket.is_empty() {
        Vec::new()
    } else {
        vec!["-S", socket]
    };
    full.extend(args);
    util::out("tmux", &full)
}

/// This process's own pane when it runs inside tmux: `(server, pane id)`.
pub fn here() -> Option<(String, String)> {
    let (tmux, pane) = (env::var("TMUX").ok()?, env::var("TMUX_PANE").ok()?);
    let mut parts = tmux.splitn(3, ',');
    let server = format!("{},{}", parts.next()?, parts.next()?);
    (!pane.is_empty()).then_some((server, pane))
}

/// The server a session lives on, as seen from this process.
pub fn server_of(session: &str) -> Option<String> {
    run(
        "",
        &[
            "display",
            "-p",
            "-t",
            &format!("={session}:"),
            "#{socket_path},#{pid}",
        ],
    )
}

pub fn has_session(server: &str, name: &str) -> bool {
    run(server, &["has-session", "-t", &format!("={name}")]).is_some()
}

/// The non-blank lines showing in a session's active pane.
pub fn pane_lines(server: &str, session: &str) -> Vec<String> {
    run(
        server,
        &["capture-pane", "-p", "-t", &format!("={session}:")],
    )
    .map(|s| {
        s.lines()
            .filter(|l| !l.trim().is_empty())
            .map(String::from)
            .collect()
    })
    .unwrap_or_default()
}

pub fn send_keys(server: &str, session: &str, keys: &[&str]) -> bool {
    let target = format!("={session}:");
    let mut args = vec!["send-keys", "-t", &target];
    args.extend(keys);
    run(server, &args).is_some()
}
