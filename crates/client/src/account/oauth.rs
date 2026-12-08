use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use logics_sso::{SsoAuthManager, SsoCallback};

use super::text::{decode, hex, unhex};
use super::{AuthError, Profile};

pub const SITE: &str = match option_env!("LOGICS_SITE") {
    Some(site) => site,
    None => "https://aeonlogics.dev",
};

pub const CLIENT_ID: &str = match option_env!("LOGICS_CLIENT_ID") {
    Some(id) => id,
    None => "",
};

const NO_RETURN: &str = "http://127.0.0.1/callback";
const WAIT: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(100);

const PAGE: &str = r#"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>{title} · Scan&amp;Fill</title><style>body{margin:0;min-height:100vh;display:grid;place-items:center;background:#fafafa;color:#18181b;font-family:Geist,"Segoe UI",system-ui,sans-serif}main{text-align:center;padding:40px 32px;max-width:380px;border:1px solid #e4e4e7;border-radius:16px;background:#fff}i{display:block;width:24px;height:3px;margin:0 auto 20px;border-radius:2px;background:#6a3ee6}h1{margin:0 0 8px;font-size:20px;font-weight:600}p{margin:0;font-size:14px;line-height:1.5;color:#71717a}@media (prefers-color-scheme:dark){body{background:#09090b;color:#fafafa}main{background:#18181b;border-color:#27272a}i{background:#a98bfa}p{color:#a1a1aa}}</style></head><body><main><i></i><h1>{title}</h1><p>{text}</p></main></body></html>"#;

pub struct SignIn {
    pub token: String,
    pub profile: Profile,
}

pub async fn sign_in(cancel: Arc<AtomicBool>) -> Result<SignIn, AuthError> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|_| AuthError::Setup)?;
    listener.set_nonblocking(true).map_err(|_| AuthError::Setup)?;
    let port = listener.local_addr().map_err(|_| AuthError::Setup)?.port();

    let sso = manager(&format!("http://127.0.0.1:{port}/callback"))?;
    let start = sso.start()?;
    if !win_ops::open_url(&start.url) {
        return Err(AuthError::Browser);
    }

    let state = start.state.clone();
    let callback = tokio::task::spawn_blocking(move || wait_for_callback(&listener, &state, &cancel))
        .await
        .map_err(|_| AuthError::Setup)??;

    let signed = sso.finish(&callback, &start.state, &start.verifier).await?;
    Ok(SignIn {
        token: signed.token,
        profile: signed.user.into(),
    })
}

pub async fn user_info(token: &str) -> Result<Profile, AuthError> {
    Ok(manager(NO_RETURN)?.user(token).await?.into())
}

pub fn seal(token: &str) -> Option<String> {
    win_ops::protect(token.as_bytes()).map(|bytes| hex(&bytes))
}

pub fn unseal(sealed: &str) -> Option<String> {
    let bytes = win_ops::unprotect(&unhex(sealed)?)?;
    String::from_utf8(bytes).ok()
}

fn manager(redirect_url: &str) -> Result<SsoAuthManager, AuthError> {
    if CLIENT_ID.is_empty() {
        return Err(AuthError::Setup);
    }
    Ok(SsoAuthManager::new(CLIENT_ID.into(), None, SITE.into(), redirect_url.into())?.with_scopes(&["email"]))
}

fn wait_for_callback(listener: &TcpListener, state: &str, cancel: &AtomicBool) -> Result<SsoCallback, AuthError> {
    let deadline = Instant::now() + WAIT;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(AuthError::Cancelled);
        }
        if Instant::now() > deadline {
            return Err(AuthError::TimedOut);
        }
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(callback) = answer(stream, state) {
                    return Ok(callback);
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(POLL),
            Err(_) => return Err(AuthError::Setup),
        }
    }
}

fn answer(mut stream: TcpStream, state: &str) -> Option<SsoCallback> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));

    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).ok()?;
    let target = line.split_whitespace().nth(1)?;

    let Some(query) = target.strip_prefix("/callback?") else {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    };
    let value = |name: &str| {
        query.split('&').find_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            (key == name).then(|| decode(value))
        })
    };

    let callback = SsoCallback {
        code: value("code"),
        state: value("state"),
        error: value("error"),
    };
    if callback.state.as_deref() != Some(state) {
        reply(&mut stream, "Link expired", "This sign-in link is old. Go back to Scan&amp;Fill and try again.");
        return None;
    }
    match callback.error {
        Some(_) => reply(&mut stream, "Sign-in cancelled", "You can close this tab and go back to Scan&amp;Fill."),
        None => reply(&mut stream, "You're signed in", "You can close this tab and go back to Scan&amp;Fill."),
    }
    Some(callback)
}

fn reply(stream: &mut TcpStream, title: &str, text: &str) {
    let body = PAGE.replace("{title}", title).replace("{text}", text);
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}
