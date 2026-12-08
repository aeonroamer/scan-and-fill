use std::collections::HashMap;
use std::path::Path;

const ENV_FILE: &str = "../../.env";
const KEYS: [&str; 2] = ["SITE", "CLIENT_ID"];

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.compile().expect("failed to embed the Windows icon");
    }
    logics_env();
}

fn logics_env() {
    println!("cargo:rerun-if-changed={ENV_FILE}");
    let file = read_env(Path::new(ENV_FILE));
    let stage = match std::env::var("PROFILE").as_deref() {
        Ok("release") => "LIVE",
        _ => "DEV",
    };

    for key in KEYS {
        let plain = format!("LOGICS_{key}");
        let staged = format!("LOGICS_{stage}_{key}");
        println!("cargo:rerun-if-env-changed={plain}");
        println!("cargo:rerun-if-env-changed={staged}");

        let value = std::env::var(&plain)
            .ok()
            .or_else(|| std::env::var(&staged).ok())
            .or_else(|| file.get(&staged).cloned())
            .filter(|value| !value.is_empty());
        match value {
            Some(value) => println!("cargo:rustc-env={plain}={value}"),
            None => println!("cargo:warning={staged} is not set in .env, sign-in won't work"),
        }
    }
}

fn read_env(path: &Path) -> HashMap<String, String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_string(), value.trim().trim_matches('"').to_string()))
        .collect()
}
