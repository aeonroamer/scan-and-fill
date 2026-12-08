use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::database::data_dir;

const FOLDER: &str = "inbox";
const TICKET: &str = "path";

fn inbox() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join(FOLDER))
}

pub fn launch_files() -> Vec<PathBuf> {
    std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .collect()
}

pub fn hand_over(paths: &[PathBuf]) {
    let Some(dir) = inbox() else {
        return;
    };
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|time| time.as_nanos())
        .unwrap_or_default();
    for (at, path) in paths.iter().enumerate() {
        let ticket = dir.join(format!("{stamp}-{at:03}.{TICKET}"));
        let _ = fs::write(ticket, path.to_string_lossy().as_bytes());
    }
}

pub fn take_opened() -> Vec<PathBuf> {
    let Some(dir) = inbox() else {
        return Vec::new();
    };
    let Ok(read) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut tickets: Vec<PathBuf> = read
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == TICKET))
        .collect();
    tickets.sort();
    tickets
        .into_iter()
        .filter_map(|ticket| {
            let target = fs::read_to_string(&ticket).ok();
            let _ = fs::remove_file(&ticket);
            target.map(PathBuf::from).filter(|path| path.is_file())
        })
        .collect()
}
