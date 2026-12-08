use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui_kit::PathPromptOptions;
use serde::{Deserialize, Serialize};

use super::*;
use crate::database::StoredBill;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ExportKind {
    Scanfill,
    Csv,
}

#[derive(Serialize, Deserialize)]
struct Pack {
    app: String,
    version: u32,
    sessions: Vec<BulkSession>,
}

const BOM: char = '\u{feff}';
const HEADER: [&str; 9] = [
    "Reference",
    "Company",
    "Bill",
    "Amount",
    "Paid",
    "Source",
    "Format",
    "Original amount",
    "Late fee",
];
const SCANNED: &str = "scanned";
const MANUAL: &str = "manual";
const MAGIC: &[u8] = b"SCANFILL";
const PACK_VERSION: u8 = 1;
const PACK_APP: &str = "Scan&Fill";
const MIX: &[u8; 32] = b"aeon-logics/scan-fill/remote-key";
const EXPORT_FAILED: &str = "Couldn't save the file. Check the folder and try again.";

impl BulkBillsPage {
    pub(super) fn export_session(&mut self, kind: ExportKind, cx_self: &mut Context<Self>) {
        let Some(session) = self.current_session() else {
            return;
        };
        let (bytes, extension) = match kind {
            ExportKind::Scanfill => (to_pack(session.to_record(cx_self)), "scanfill"),
            ExportKind::Csv => (to_csv(&session.bills.read(cx_self).to_stored()).into_bytes(), "csv"),
        };
        let name = format!("{}.{extension}", file_name(&session.name));
        let target = cx_self.prompt_for_new_path(&documents(), Some(name.as_str()));

        cx_self
            .spawn(async move |this, cx| {
                let Ok(Ok(Some(path))) = target.await else {
                    return;
                };
                let saved = std::fs::write(&path, bytes);
                let _ = this.update(cx, |this, cx_self| {
                    if let Err(e) = saved {
                        tracing::error!("export to {} failed: {e}", path.display());
                        this.duplicate = None;
                        this.error = Some(EXPORT_FAILED.into());
                        cx_self.notify();
                    }
                });
            })
            .detach();
    }

    pub(super) fn import_sessions(&mut self, cx_self: &mut Context<Self>) {
        if self.is_running(cx_self) {
            return;
        }
        let picked = cx_self.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Import".into()),
        });

        cx_self
            .spawn(async move |this, cx| {
                let Ok(Ok(Some(paths))) = picked.await else {
                    return;
                };
                let _ = this.update(cx, |this, cx_self| this.import_paths(paths, cx_self));
            })
            .detach();
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    pub fn import_paths(&mut self, paths: Vec<PathBuf>, cx_self: &mut Context<Self>) {
        if self.is_running(cx_self) {
            return;
        }
        let files: Vec<(PathBuf, Option<Vec<u8>>)> = paths
            .into_iter()
            .map(|path| {
                let bytes = std::fs::read(&path).ok();
                (path, bytes)
            })
            .collect();
        self.take_imports(files, cx_self);
    }

    fn take_imports(&mut self, files: Vec<(PathBuf, Option<Vec<u8>>)>, cx_self: &mut Context<Self>) {
        self.commit_edit(cx_self);
        self.commit_rename(cx_self);
        self.reset_row_state();
        let mut empty = Vec::new();
        for (path, bytes) in files {
            let bytes = bytes.unwrap_or_default();
            if bytes.starts_with(MAGIC) {
                match from_pack(&bytes) {
                    Some(sessions) if !sessions.is_empty() => {
                        for record in sessions {
                            self.add_record(record, cx_self);
                        }
                    }
                    _ => empty.push(session_name(&path)),
                }
                continue;
            }
            let entries = read_bills(&String::from_utf8_lossy(&bytes));
            let name = session_name(&path);
            if entries.is_empty() {
                empty.push(name);
                continue;
            }
            let session = self.fresh_session(Some(name.into()), entries, cx_self);
            let key = session.key.clone();
            self.sessions.insert(0, session);
            self.current = Some(0);
            self.save_session(&key, cx_self);
        }
        if !empty.is_empty() {
            self.error = Some(format!("No bills found in {}.", empty.join(", ")).into());
        }
        cx_self.notify();
    }
}

impl BulkBillsPage {
    fn add_record(&mut self, record: BulkSession, cx_self: &mut Context<Self>) {
        let now = Utc::now().timestamp_millis();
        let key = format!("{now}-{}", self.sessions.len());
        let entries: Vec<Entry> = record.bills.into_iter().map(Entry::from_stored).collect();
        let session = self.make_session(
            key.clone(),
            record.name.into(),
            record.created_at,
            now,
            entries,
            record.cursor.map(|cursor| cursor as usize),
            cx_self,
        );
        self.sessions.insert(0, session);
        self.current = Some(0);
        self.save_session(&key, cx_self);
    }
}

fn to_pack(record: BulkSession) -> Vec<u8> {
    let pack = Pack {
        app: PACK_APP.into(),
        version: PACK_VERSION.into(),
        sessions: vec![record],
    };
    let mut body = serde_json::to_vec(&pack).unwrap_or_default();
    mix(&mut body);
    let mut out = Vec::with_capacity(MAGIC.len() + 1 + body.len());
    out.extend_from_slice(MAGIC);
    out.push(PACK_VERSION);
    out.extend_from_slice(&body);
    out
}

fn from_pack(bytes: &[u8]) -> Option<Vec<BulkSession>> {
    let rest = bytes.strip_prefix(MAGIC)?;
    let (&version, body) = rest.split_first()?;
    if version != PACK_VERSION {
        return None;
    }
    let mut body = body.to_vec();
    mix(&mut body);
    let pack: Pack = serde_json::from_slice(&body).ok()?;
    Some(pack.sessions)
}

fn mix(data: &mut [u8]) {
    for (at, byte) in data.iter_mut().enumerate() {
        *byte ^= MIX[at % MIX.len()] ^ (at as u8).wrapping_mul(167) ^ (at >> 8) as u8;
    }
}

fn to_csv(bills: &[StoredBill]) -> String {
    let mut out = String::new();
    out.push(BOM);
    push_row(&mut out, HEADER.iter().map(|cell| cell.to_string()));
    for bill in bills {
        push_row(
            &mut out,
            [
                format!("=\"{}\"", bill.reference),
                bill.company.clone().unwrap_or_default(),
                bill.label.clone().unwrap_or_default(),
                bill.amount.map(|amount| amount.to_string()).unwrap_or_default(),
                yes_no(bill.paid.unwrap_or(false)),
                bill.source.clone(),
                bill.format.clone().unwrap_or_default(),
                bill.original_amount.map(|amount| amount.to_string()).unwrap_or_default(),
                yes_no(bill.late_fee),
            ],
        );
    }
    out
}

fn push_row(out: &mut String, cells: impl IntoIterator<Item = String>) {
    let line: Vec<String> = cells.into_iter().map(|cell| quote(&cell)).collect();
    out.push_str(&line.join(","));
    out.push_str("\r\n");
}

fn quote(cell: &str) -> String {
    if cell.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_string()
    }
}

fn yes_no(value: bool) -> String {
    if value { "Yes" } else { "No" }.to_string()
}

fn read_bills(text: &str) -> Vec<Entry> {
    let text = text.trim_start_matches(BOM);
    let rows = parse_rows(text, delimiter(text));
    let Some(first) = rows.first() else {
        return Vec::new();
    };
    let columns: Vec<String> = first.iter().map(|cell| cell.trim().to_lowercase()).collect();
    let mut seen = HashSet::new();
    let entries: Vec<Entry> = match columns.iter().position(|cell| cell == "reference") {
        Some(_) => rows[1..]
            .iter()
            .filter_map(|row| from_export(&columns, row))
            .collect(),
        None => rows.iter().filter_map(|row| from_cells(row)).collect(),
    };
    entries
        .into_iter()
        .filter(|entry| seen.insert(entry.reference.clone()))
        .collect()
}

fn from_export(columns: &[String], row: &[String]) -> Option<Entry> {
    let cell = |name: &str| {
        columns
            .iter()
            .position(|column| column == name)
            .and_then(|at| row.get(at))
            .map(|value| unwrap_cell(value))
            .filter(|value| !value.is_empty())
    };
    let reference = clean_reference(&cell("reference")?)?;
    let format = cell("format");
    let scanned = cell("source").as_deref() == Some(SCANNED) && format.is_some();
    let amount = cell("amount").and_then(|value| number(&value));
    let stored = StoredBill {
        reference,
        source: if scanned { SCANNED } else { MANUAL }.into(),
        format: format.filter(|_| scanned),
        label: cell("bill").filter(|_| scanned),
        company: cell("company").filter(|_| scanned),
        late_fee: cell("late fee").is_some_and(|value| truthy(&value)),
        original_amount: cell("original amount")
            .and_then(|value| number(&value))
            .or(amount)
            .filter(|_| scanned),
        amount,
        paid: Some(cell("paid").is_some_and(|value| truthy(&value))),
    };
    Some(Entry::from_stored(stored))
}

fn from_cells(row: &[String]) -> Option<Entry> {
    let today = Local::now().date_naive();
    let cells: Vec<String> = row.iter().map(|cell| unwrap_cell(cell)).collect();
    cells
        .iter()
        .find_map(|cell| Bill::parse(cell, today).map(Entry::scanned))
        .or_else(|| {
            cells
                .iter()
                .find_map(|cell| clean_reference(cell))
                .map(|reference| Entry::manual(reference.into()))
        })
}

fn unwrap_cell(cell: &str) -> String {
    let cell = cell.trim();
    let cell = cell.strip_prefix('=').unwrap_or(cell);
    cell.trim_matches('"').trim().to_string()
}

fn number(value: &str) -> Option<u32> {
    let digits: String = value
        .split('.')
        .next()?
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

fn truthy(value: &str) -> bool {
    matches!(value.to_lowercase().as_str(), "yes" | "true" | "1" | "paid" | "y")
}

fn delimiter(text: &str) -> char {
    let line = text.lines().next().unwrap_or_default();
    [',', ';', '\t']
        .into_iter()
        .max_by_key(|sep| line.matches(*sep).count())
        .filter(|sep| line.contains(*sep))
        .unwrap_or(',')
}

fn parse_rows(text: &str, sep: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' if quoted => quoted = false,
            '"' if cell.trim().is_empty() || cell.trim() == "=" => {
                quoted = true;
            }
            c if c == sep && !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                if row.iter().any(|cell| !cell.trim().is_empty()) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
            }
            c => cell.push(c),
        }
    }
    row.push(cell);
    if row.iter().any(|cell| !cell.trim().is_empty()) {
        rows.push(row);
    }
    rows
}

fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '-' })
        .collect();
    let clean = clean.trim().to_string();
    if clean.is_empty() { "bills".into() } else { clean }
}

fn session_name(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Imported".into())
}

fn documents() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(|home| PathBuf::from(home).join("Documents"))
        .filter(|path| path.is_dir())
        .unwrap_or_else(|| PathBuf::from("."))
}
