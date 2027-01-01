//! Shows what MEW is doing on the user's Discord profile, as discord.go does.
use crate::settings::{Settings, data_dir};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    ffi::c_void,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const CLIENT: &str = "1513804565366177882";
const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const SECURITY_IDENTIFICATION: u32 = 0x1_0000;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetNamedPipeServerProcessId(pipe: *mut c_void, pid: *mut u32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn QueryFullProcessImageNameW(process: *mut c_void, flags: u32, name: *mut u16, size: *mut u32) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn PeekNamedPipe(pipe: *mut c_void, buf: *mut c_void, size: u32, read: *mut u32, available: *mut u32, left: *mut u32) -> i32;
}

/// Starts the thread. Send it (details, state) whenever the activity changes; it ends with the sender.
pub fn start() -> Sender<(String, String)> {
    let (tx, rx) = channel();
    std::thread::spawn(move || run(&rx));
    tx
}

fn run(changes: &Receiver<(String, String)>) {
    let started = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut open: HashMap<u32, File> = HashMap::new();
    let mut shown = (String::new(), String::new());
    loop {
        match changes.recv_timeout(Duration::from_secs(5)) {
            Ok(now) => shown = now,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let (settings, _) = Settings::load(data_dir().join("Settings").join("settings.json"));
        if !settings.on("discordRPC") {
            open.clear();
            continue;
        }
        for i in 0..10 {
            if !open.contains_key(&i) && let Some(pipe) = connect(&format!(r"\\.\pipe\discord-ipc-{i}")) {
                open.insert(i, pipe);
            }
        }
        let activity = activity(&shown, started).to_string();
        open.retain(|_, pipe| drain(pipe).and_then(|()| pipe.write_all(&frame(FRAME, &activity))).is_ok());
    }
}

fn frame(kind: u32, text: &str) -> Vec<u8> {
    [&kind.to_le_bytes()[..], &(text.len() as u32).to_le_bytes(), text.as_bytes()].concat()
}

fn activity((details, state): &(String, String), started: u64) -> Value {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    json!({ "cmd": "SET_ACTIVITY", "nonce": nonce.to_string(), "args": { "pid": std::process::id(), "activity": {
        "details": details, "state": state, "timestamps": { "start": started },
        "assets": { "large_image": "mew_logo", "large_text": "MEW" },
        "buttons": [{ "label": "View on GitHub", "url": crate::pages::info::GITHUB }, { "label": "Join our Discord", "url": "https://discord.gg/nv9GrqTVM3" }],
    } } })
}

/// Opens the pipe, but only keeps it when Discord itself is on the other end.
fn connect(name: &str) -> Option<File> {
    let mut pipe = OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(name).ok()?;
    if !owner(&pipe)?.to_lowercase().starts_with("discord") {
        return None;
    }
    pipe.write_all(&frame(HANDSHAKE, &json!({ "v": "1", "client_id": CLIENT }).to_string())).ok()?;
    Some(pipe)
}

/// The file name of the program serving the pipe.
fn owner(pipe: &File) -> Option<String> {
    const QUERY_LIMITED: u32 = 0x1000;
    let (mut pid, mut name, mut size) = (0, [0u16; 1024], 1024);
    // SAFETY: the pipe's handle is open, the out pointers are valid, and the process handle is closed once.
    let found = unsafe {
        if GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) == 0 {
            return None;
        }
        let process = OpenProcess(QUERY_LIMITED, 0, pid);
        if process.is_null() {
            return None;
        }
        let found = QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut size);
        CloseHandle(process);
        found
    };
    let path = String::from_utf16_lossy(&name[..size as usize]);
    (found != 0).then(|| path.rsplit('\\').next().unwrap_or_default().to_owned())
}

/// Reads away Discord's answers. Fails when it has closed the connection.
fn drain(pipe: &mut File) -> io::Result<()> {
    loop {
        let mut waiting = 0;
        // SAFETY: the handle is open and only `waiting` is written to. Reading without asking first would block.
        if unsafe { PeekNamedPipe(pipe.as_raw_handle(), std::ptr::null_mut(), 0, std::ptr::null_mut(), &mut waiting, std::ptr::null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if waiting < 8 {
            return Ok(());
        }
        let mut head = [0; 8];
        pipe.read_exact(&mut head)?;
        let [kind, size] = [&head[..4], &head[4..]].map(|b| u32::from_le_bytes(b.try_into().unwrap()));
        if kind == CLOSE || size > 1 << 20 {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        pipe.read_exact(&mut vec![0; size as usize])?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_carry_their_kind_and_length() {
        assert_eq!(frame(FRAME, "{}"), [1, 0, 0, 0, 2, 0, 0, 0, b'{', b'}']);
        let a = activity(&("Browsing".into(), "x".into()), 5);
        assert_eq!((&a["args"]["activity"]["details"], &a["args"]["activity"]["timestamps"]["start"]), (&json!("Browsing"), &json!(5)));
    }
}
