//! Talks to mew-helper.exe, which runs MEW's Go code. Dropping a Backend ends its helper.
use eframe::egui::Context;
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, TryRecvError, channel},
    },
    time::{Duration, Instant},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const GONE: &str = "MEW's helper stopped unexpectedly. Please try again.";

pub type Outcome = Result<Value, String>;

/// The answer to one call, once it arrives.
pub struct Reply(Receiver<Outcome>);

impl Reply {
    pub fn take(&self) -> Option<Outcome> {
        match self.0.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(GONE.into())),
        }
    }
}

/// Takes the answer out of a slot when it is there.
pub fn ready(slot: &mut Option<Reply>) -> Option<Outcome> {
    let outcome = slot.as_ref()?.take()?;
    *slot = None;
    Some(outcome)
}

/// An argument whose contents the helper reads itself, so this process never loads the file.
pub fn file(path: &std::path::Path) -> Value {
    json!({ "$file": path.to_string_lossy() })
}

type Waiting = Arc<Mutex<Option<HashMap<u64, Sender<Outcome>>>>>;

pub struct Backend {
    child: Child,
    waiting: Waiting,
    events: Receiver<(String, Value)>,
    next: Cell<u64>,
    heavy: bool,
}

impl Backend {
    /// `mode` is "serve" for the app's own helper or "job" for one heavy task.
    pub fn start(mode: &str, ctx: &Context) -> Result<Self, String> {
        let dir = std::env::current_exe().map_err(|e| e.to_string())?.parent().unwrap().to_owned();
        let mut child = Command::new(dir.join("mew-helper.exe"))
            .arg(mode)
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Could not start mew-helper.exe: {e}"))?;
        let out = BufReader::new(child.stdout.take().unwrap());
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let (tx, events) = channel();
        let (shared, ctx) = (waiting.clone(), ctx.clone());
        std::thread::spawn(move || {
            for line in out.lines().map_while(Result::ok) {
                crate::look::want_fonts(&line);
                match parse(&line) {
                    Some(Message::Answer(id, outcome)) => {
                        if let Some(tx) = shared.lock().unwrap().as_mut().and_then(|w| w.remove(&id)) {
                            let _ = tx.send(outcome);
                        }
                    }
                    Some(Message::Event(name, data)) => _ = tx.send((name, data)),
                    None => continue,
                }
                ctx.request_repaint();
            }
            // Dropping the senders tells every waiting page that the helper is gone.
            *shared.lock().unwrap() = None;
            ctx.request_repaint();
        });
        Ok(Self { child, waiting, events, next: Cell::new(1), heavy: mode == "job" })
    }

    pub fn call(&self, method: &str, args: Value) -> Reply {
        let (tx, rx) = channel();
        let id = self.next.replace(self.next.get() + 1);
        if let Some(waiting) = self.waiting.lock().unwrap().as_mut() {
            waiting.insert(id, tx);
        }
        let line = format!("{}\n", json!({ "id": id, "method": method, "args": args }));
        // A failed write means the helper died; its reader thread reports that.
        let _ = self.child.stdin.as_ref().unwrap().write_all(line.as_bytes());
        Reply(rx)
    }

    /// False once the helper has stopped by itself.
    pub fn alive(&self) -> bool {
        self.waiting.lock().unwrap().is_some()
    }

    fn busy(&self) -> bool {
        self.waiting.lock().unwrap().as_ref().is_some_and(|w| !w.is_empty())
    }

    pub fn event(&self) -> Option<(String, Value)> {
        self.events.try_recv().ok()
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        // A save that was just asked for may still be writing its file.
        let end = Instant::now() + Duration::from_secs(1);
        while !self.heavy && self.busy() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Debug, PartialEq)]
enum Message {
    Answer(u64, Outcome),
    Event(String, Value),
}

fn parse(line: &str) -> Option<Message> {
    let mut msg: Value = serde_json::from_str(line).ok()?;
    if let Some(id) = msg["id"].as_u64() {
        return Some(Message::Answer(id, match msg["error"].as_str() {
            Some(e) => Err(e.into()),
            None => Ok(msg["value"].take()),
        }));
    }
    Some(Message::Event(msg["event"].as_str()?.into(), msg["data"].take()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_helper_lines() {
        assert_eq!(parse(r#"{"id":3,"value":[1]}"#), Some(Message::Answer(3, Ok(json!([1])))));
        assert_eq!(parse(r#"{"id":4,"error":"bad"}"#), Some(Message::Answer(4, Err("bad".into()))));
        assert_eq!(parse(r#"{"event":"quit","data":null}"#), Some(Message::Event("quit".into(), Value::Null)));
        assert_eq!(parse("noise"), None);
    }
}
