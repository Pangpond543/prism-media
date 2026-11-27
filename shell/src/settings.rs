//! Small JSON settings files in %APPDATA%\Prism Media\ (shared.json = language + theme for both apps).
use serde::{de::DeserializeOwned, Serialize};
use std::path::PathBuf;

pub fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let d = base.join("Prism Media");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    std::fs::read(dir().join(name))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save<T: Serialize>(name: &str, v: &T) {
    if let Ok(b) = serde_json::to_vec_pretty(v) {
        let p = dir().join(name);
        let tmp = p.with_extension("tmp");
        if std::fs::write(&tmp, b).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Default, Clone)]
#[serde(default)]
pub struct Shared {
    pub lang: String,  // "th" | "en"
    pub theme: String, // "light" | "dark"
    pub look: String,  // "glass" | "classic" (empty = glass)
}

/// Write panics to `%APPDATA%\Prism Media\crash.log` (the apps have no console and abort on panic,
/// so without this a crash leaves no trace at all).
pub fn install_crash_log(app: &'static str) {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let bt = std::backtrace::Backtrace::force_capture();
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir().join("crash.log")) {
            let _ = writeln!(f, "[{secs}] {app} {} panic: {info}\n{bt}\n", env!("CARGO_PKG_VERSION"));
        }
        prev(info);
    }));
}

/// Folder that holds the running exe (and `runtime\`).
pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Locate a bundled runtime file: `<exe>\runtime\name`, `<exe>\name`, `PRISM_RUNTIME`, dev tree.
pub fn runtime(name: &str) -> Option<PathBuf> {
    let mut c = vec![exe_dir().join("runtime").join(name), exe_dir().join(name)];
    if let Some(r) = std::env::var_os("PRISM_RUNTIME") {
        c.push(PathBuf::from(r).join(name));
    }
    c.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("app").join("runtime").join(name));
    c.into_iter().find(|p| p.exists())
}
