use std::{
    collections::{HashMap, HashSet},
    net::{IpAddr, Ipv4Addr, UdpSocket},
    sync::{Arc, RwLock},
    time::Duration,
};

use async_channel::{Receiver, Sender};
use futures_util::{SinkExt, StreamExt};
use gpui_kit::{App, AppContext, Context, Entity, EventEmitter, Global, SharedString, Task};
use mdns_sd::{ServiceDaemon, ServiceInfo};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

use super::{Account, AppSettings, Io};

const PORT: u16 = 47620;
const SERVICE: &str = "_scanfill._tcp.local.";
const HANDSHAKE: Duration = Duration::from_secs(5);
const IDLE: Duration = Duration::from_secs(20);
const RETRY: Duration = Duration::from_millis(500);
const KEY_BYTES: usize = 16;
const OPEN_PAGE: &str = "Open Phone scans on your PC first.";

#[derive(Clone, Debug, PartialEq)]
pub enum PhoneStatus {
    Starting,
    Waiting,
    Connected(SharedString),
    Failed(SharedString),
}

#[derive(Clone, Debug)]
pub enum PhoneEvent {
    Scan { id: u64, raw: String, typed: bool },
    Delete { reference: SharedString },
}

pub enum Reply {
    Added {
        company: SharedString,
        amount: u32,
        reference: SharedString,
    },
    Duplicate,
    Rejected(String),
}

enum Incoming {
    Ready(u16),
    Failed(String),
    Joined {
        conn: u64,
        phone: String,
        out: Sender<String>,
    },
    Left(u64),
    Scan {
        conn: u64,
        id: u64,
        raw: String,
        typed: bool,
    },
    Delete {
        conn: u64,
        id: u64,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum FromPhone {
    Hello { key: String, phone: String },
    Scan { id: u64, raw: String },
    Manual { id: u64, reference: String },
    Delete { id: u64 },
    Ping {},
}

struct Beacon(ServiceDaemon);

impl Beacon {
    fn start(pc: &str, port: u16) -> Option<Self> {
        let daemon = ServiceDaemon::new().ok()?;
        let host = format!("{}.local.", dns_label(pc));
        let info = ServiceInfo::new(SERVICE, pc, &host, "", port, &[("v", "1")][..])
            .ok()?
            .enable_addr_auto();
        daemon.register(info).ok()?;
        Some(Self(daemon))
    }
}

impl Drop for Beacon {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}

pub struct PhoneLink {
    status: PhoneStatus,
    pc: SharedString,
    host: Option<IpAddr>,
    port: u16,
    key: Arc<RwLock<String>>,
    active: bool,
    conn: u64,
    out: Option<Sender<String>>,
    ids: HashMap<u64, SharedString>,
    told_paid: HashSet<u64>,
    _beacon: Option<Beacon>,
    _task: Option<Task<()>>,
}

impl EventEmitter<PhoneEvent> for PhoneLink {}

struct ActivePhone(Entity<PhoneLink>);

impl Global for ActivePhone {}

impl PhoneLink {
    pub fn get(cx: &mut App) -> Entity<Self> {
        if let Some(active) = cx.try_global::<ActivePhone>() {
            return active.0.clone();
        }
        let key = AppSettings::get(cx)
            .phone_key
            .clone()
            .filter(|key| key.len() == KEY_BYTES * 2)
            .unwrap_or_else(|| {
                let key = new_key();
                let saved = key.clone();
                AppSettings::update(cx, |settings| settings.phone_key = Some(saved));
                key
            });
        let phone = cx.new(|cx_self| {
            let mut phone = Self {
                status: PhoneStatus::Starting,
                pc: computer_name().into(),
                host: None,
                port: 0,
                key: Arc::new(RwLock::new(key)),
                active: false,
                conn: 0,
                out: None,
                ids: HashMap::new(),
                told_paid: HashSet::new(),
                _beacon: None,
                _task: None,
            };
            phone.start(cx_self);
            phone
        });
        cx.set_global(ActivePhone(phone.clone()));
        phone
    }

    pub fn status(&self) -> &PhoneStatus {
        &self.status
    }

    pub fn is_connected(&self) -> bool {
        matches!(self.status, PhoneStatus::Connected(_))
    }

    pub fn pc(&self) -> SharedString {
        self.pc.clone()
    }

    pub fn address(&self) -> Option<String> {
        let host = self.host?;
        (self.port > 0).then(|| format!("{host}:{}", self.port))
    }

    pub fn pairing_code(&self) -> Option<String> {
        let address = self.address()?;
        let key = self.key.read().ok()?.clone();
        Some(format!(
            "scanfill://{address}?key={key}&pc={}",
            url_encode(&self.pc)
        ))
    }

    pub fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    pub fn new_pairing_code(&mut self, cx_self: &mut Context<Self>) {
        let key = new_key();
        if let Ok(mut current) = self.key.write() {
            *current = key.clone();
        }
        AppSettings::update(cx_self, |settings| settings.phone_key = Some(key));
        self.out = None;
        self.ids.clear();
        self.told_paid.clear();
        if self.is_connected() {
            self.status = PhoneStatus::Waiting;
        }
        tracing::info!("phone pairing code replaced");
        cx_self.notify();
    }

    pub fn reply(&mut self, id: u64, reply: Reply) {
        let result = match reply {
            Reply::Added {
                company,
                amount,
                reference,
            } => {
                let message = json!({
                    "id": id,
                    "status": "added",
                    "company": company.as_ref(),
                    "amount": amount,
                    "reference": reference.as_ref(),
                });
                self.ids.insert(id, reference);
                self.told_paid.remove(&id);
                message
            }
            Reply::Duplicate => json!({ "id": id, "status": "duplicate" }),
            Reply::Rejected(reason) => json!({ "id": id, "status": "rejected", "reason": reason }),
        };
        self.send(json!({ "result": result }));
    }

    pub fn sync_paid(&mut self, paid: &HashSet<SharedString>) {
        let newly: Vec<u64> = self
            .ids
            .iter()
            .filter(|(id, reference)| paid.contains(*reference) && !self.told_paid.contains(id))
            .map(|(id, _)| *id)
            .collect();
        for id in newly {
            self.told_paid.insert(id);
            self.send(json!({ "paid": { "id": id } }));
        }
    }

    fn start(&mut self, cx_self: &mut Context<Self>) {
        let (tx, rx) = async_channel::unbounded();
        Io::spawn(cx_self, serve(self.key.clone(), tx));
        self._task = Some(cx_self.spawn(async move |this, cx| {
            while let Ok(incoming) = rx.recv().await {
                if this
                    .update(cx, |phone, cx_self| phone.receive(incoming, cx_self))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn receive(&mut self, incoming: Incoming, cx_self: &mut Context<Self>) {
        match incoming {
            Incoming::Ready(port) => {
                self.port = port;
                self.host = local_ip();
                self.status = PhoneStatus::Waiting;
                self._beacon = Beacon::start(&self.pc, port);
                if self._beacon.is_none() {
                    tracing::warn!("couldn't announce the phone server on the network");
                }
                tracing::info!(port, host = ?self.host, "phone server listening");
            }
            Incoming::Failed(reason) => {
                tracing::error!(%reason, "phone server couldn't start");
                self.status = PhoneStatus::Failed(reason.into());
            }
            Incoming::Joined { conn, phone, out } => {
                tracing::info!(%phone, "phone connected");
                self.conn = conn;
                self.out = Some(out);
                self.status = PhoneStatus::Connected(phone.into());
                self.send(self.welcome(cx_self));
            }
            Incoming::Left(conn) if conn == self.conn => {
                tracing::info!("phone disconnected");
                self.out = None;
                self.status = PhoneStatus::Waiting;
            }
            Incoming::Left(_) => return,
            Incoming::Scan {
                conn,
                id,
                raw,
                typed,
            } if conn == self.conn => {
                if self.active {
                    cx_self.emit(PhoneEvent::Scan { id, raw, typed });
                } else {
                    self.reply(id, Reply::Rejected(OPEN_PAGE.into()));
                }
                return;
            }
            Incoming::Delete { conn, id } if conn == self.conn => {
                if let Some(reference) = self.ids.remove(&id) {
                    self.told_paid.remove(&id);
                    cx_self.emit(PhoneEvent::Delete { reference });
                }
                return;
            }
            Incoming::Scan { .. } | Incoming::Delete { .. } => return,
        }
        cx_self.notify();
    }

    fn welcome(&self, cx: &App) -> Value {
        let profile = Account::profile(cx);
        json!({
            "welcome": {
                "pc": self.pc.as_ref(),
                "name": profile.map(|profile| profile.name.clone()),
                "email": profile.and_then(|profile| profile.email.clone()),
                "picture": profile.and_then(|profile| profile.picture.clone()),
            }
        })
    }

    fn send(&mut self, message: Value) {
        let Some(out) = &self.out else {
            return;
        };
        if out.try_send(message.to_string()).is_err() {
            self.out = None;
        }
    }
}

async fn serve(key: Arc<RwLock<String>>, events: Sender<Incoming>) {
    let listener = match TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT)).await {
        Ok(listener) => Ok(listener),
        Err(_) => TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await,
    };
    let listener = match listener {
        Ok(listener) => listener,
        Err(e) => {
            let _ = events.send(Incoming::Failed(e.to_string())).await;
            return;
        }
    };
    let port = listener.local_addr().map(|addr| addr.port()).unwrap_or(0);
    if events.send(Incoming::Ready(port)).await.is_err() {
        return;
    }

    let mut conn = 0;
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                conn += 1;
                tokio::spawn(talk(conn, stream, key.clone(), events.clone()));
            }
            Err(e) => {
                tracing::warn!("phone connection failed: {e}");
                tokio::time::sleep(RETRY).await;
            }
        }
        if events.is_closed() {
            return;
        }
    }
}

async fn talk(conn: u64, stream: TcpStream, key: Arc<RwLock<String>>, events: Sender<Incoming>) {
    let Ok(Ok(mut ws)) = tokio::time::timeout(HANDSHAKE, accept_async(stream)).await else {
        return;
    };
    let Some(phone) = hello(&mut ws, &key).await else {
        let _ = ws.send(Message::text(json!({ "denied": {} }).to_string())).await;
        let _ = ws.close(None).await;
        return;
    };

    let (out, outbox): (Sender<String>, Receiver<String>) = async_channel::unbounded();
    if events
        .send(Incoming::Joined { conn, phone, out })
        .await
        .is_err()
    {
        return;
    }

    loop {
        tokio::select! {
            incoming = tokio::time::timeout(IDLE, ws.next()) => {
                let Ok(Some(Ok(message))) = incoming else {
                    break;
                };
                if message.is_close() {
                    break;
                }
                let event = match parse(&message) {
                    Some(FromPhone::Ping {}) => {
                        if ws.send(Message::text(json!({ "pong": {} }).to_string())).await.is_err() {
                            break;
                        }
                        continue;
                    }
                    Some(FromPhone::Scan { id, raw }) => Incoming::Scan {
                        conn,
                        id,
                        raw,
                        typed: false,
                    },
                    Some(FromPhone::Manual { id, reference }) => Incoming::Scan {
                        conn,
                        id,
                        raw: reference,
                        typed: true,
                    },
                    Some(FromPhone::Delete { id }) => Incoming::Delete { conn, id },
                    Some(FromPhone::Hello { .. }) | None => continue,
                };
                if events.send(event).await.is_err() {
                    break;
                }
            }
            outgoing = outbox.recv() => {
                let Ok(text) = outgoing else {
                    break;
                };
                if ws.send(Message::text(text)).await.is_err() {
                    break;
                }
            }
        }
    }
    let _ = ws.close(None).await;
    let _ = events.send(Incoming::Left(conn)).await;
}

async fn hello(ws: &mut WebSocketStream<TcpStream>, key: &RwLock<String>) -> Option<String> {
    let message = tokio::time::timeout(HANDSHAKE, ws.next()).await.ok()??.ok()?;
    let FromPhone::Hello { key: given, phone } = parse(&message)? else {
        return None;
    };
    let expected = key.read().ok()?.clone();
    (given == expected).then(|| phone.trim().chars().take(40).collect())
}

fn parse(message: &Message) -> Option<FromPhone> {
    serde_json::from_str(message.to_text().ok()?).ok()
}

fn new_key() -> String {
    let mut bytes = [0u8; KEY_BYTES];
    if getrandom::fill(&mut bytes).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|time| time.as_nanos())
            .unwrap_or_default();
        bytes.copy_from_slice(&nanos.to_le_bytes());
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn computer_name() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "Scan&Fill PC".into())
}

fn local_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(10, 255, 255, 255), 1)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}

fn dns_label(name: &str) -> String {
    let label: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let label = label.trim_matches('-');
    if label.is_empty() {
        "scanfill".into()
    } else {
        label.into()
    }
}

fn url_encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}
