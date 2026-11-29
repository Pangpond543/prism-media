//! Prism self-update from a GitHub repository ("owner/name"), same behaviour as Prism Size:
//! check `releases/latest` (404 → version in Cargo.toml on the default branch), then download the
//! Windows release zip, unpack it with tar.exe, verify it really is Prism Media and copy it over the
//! program folder. Never touches `prism.config.json`. Uses the system curl.exe (no TLS stack inside).
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

pub const EXPECT_NAME: &str = "prism-media";
const HOSTS: [&str; 5] = ["api.github.com", "github.com", "codeload.github.com", "raw.githubusercontent.com", "objects.githubusercontent.com"];

#[cfg(windows)]
fn hide(c: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000)
}
#[cfg(not(windows))]
fn hide(c: &mut Command) -> &mut Command { c }

pub fn valid_repo(r: &str) -> bool {
    let mut it = r.split('/');
    let ok = |s: Option<&str>| s.is_some_and(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)));
    ok(it.next()) && ok(it.next()) && it.next().is_none()
}

/// `prism.config.json` → repo (accepts a full github URL).
pub fn repo_name() -> String {
    let p = crate::settings::exe_dir().join("prism.config.json");
    let s = std::fs::read_to_string(&p)
        .or_else(|_| std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../app/prism.config.json")))
        .unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&s).unwrap_or_default();
    let mut r = v.get("repo").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    if let Some(i) = r.find("github.com/") {
        r = r[i + 11..].to_string();
    }
    let r = r.trim_end_matches(".git").trim_matches('/').to_string();
    if valid_repo(&r) { r } else { String::new() }
}

fn curl() -> PathBuf {
    let sys = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows"));
    let p = sys.join("System32").join("curl.exe");
    if p.exists() { p } else { PathBuf::from("curl") }
}

fn host_ok(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|r| r.split('/').next())
        .is_some_and(|h| HOSTS.contains(&h))
}

/// GET → (status, body)
fn get(url: &str) -> Result<(u32, String), String> {
    if !host_ok(url) {
        return Err("blocked host".into());
    }
    let out = hide(Command::new(curl()).args([
        "-sL", "--proto", "=https", "--max-time", "20", "-H", "User-Agent: prism-updater", "-H", "Accept: application/vnd.github+json",
        "-w", "\n%{http_code}", url,
    ]))
    .output()
    .map_err(|e| e.to_string())?;
    let s = String::from_utf8_lossy(&out.stdout).to_string();
    let (body, code) = s.rsplit_once('\n').unwrap_or(("", "0"));
    let code: u32 = code.trim().parse().unwrap_or(0);
    if code == 0 {
        return Err("network".into());
    }
    Ok((code, body.to_string()))
}

fn nums(v: &str) -> [u64; 3] {
    let v = v.trim_start_matches(|c: char| !c.is_ascii_digit());
    let mut o = [0u64; 3];
    for (i, p) in v.split(['.', '+', '-']).take(3).enumerate() {
        o[i] = p.parse().unwrap_or(0);
    }
    o
}
pub fn newer(remote: &str, local: &str) -> bool {
    nums(remote) > nums(local)
}

#[derive(Clone, Debug, Default)]
pub struct Check {
    pub latest: String,
    pub current: String,
    pub has_update: bool,
    pub asset: Option<(String, String, u64)>, // name, url, size
}

pub fn check(repo: &str, current: &str) -> Result<Check, String> {
    if !valid_repo(repo) {
        return Err("norepo".into());
    }
    let (code, body) = get(&format!("https://api.github.com/repos/{repo}/releases/latest")).map_err(|_| "network".to_string())?;
    let mut c = Check { current: current.to_string(), ..Default::default() };
    // 403 / 429 from the API = too many checks from this internet address (60 an hour without a login)
    let limited = |code: u32| code == 403 || code == 429;
    if limited(code) {
        return Err("ratelimit".into());
    }
    if code == 200 {
        let v: serde_json::Value = serde_json::from_str(&body).map_err(|_| "network".to_string())?;
        c.latest = v["tag_name"].as_str().unwrap_or("").trim_start_matches(['v', 'V']).to_string();
        if let Some(a) = v["assets"].as_array() {
            c.asset = a
                .iter()
                .filter_map(|a| Some((a["name"].as_str()?.to_string(), a["browser_download_url"].as_str()?.to_string(), a["size"].as_u64().unwrap_or(0))))
                .find(|(n, _, _)| n.to_ascii_lowercase().ends_with(".zip") && n.to_ascii_lowercase().contains("win"));
        }
    } else if code == 404 {
        // no releases yet → is there a repo at all? compare against the workspace version
        let (c2, toml) = get(&format!("https://raw.githubusercontent.com/{repo}/HEAD/Cargo.toml")).map_err(|_| "network".to_string())?;
        if c2 == 404 {
            let (c3, _) = get(&format!("https://api.github.com/repos/{repo}")).map_err(|_| "network".to_string())?;
            return Err(if c3 == 404 { "notfound" } else if limited(c3) { "ratelimit" } else { "noversion" }.into());
        }
        c.latest = toml
            .lines()
            .find(|l| l.trim_start().starts_with("version"))
            .and_then(|l| l.split('"').nth(1))
            .unwrap_or("")
            .to_string();
    } else {
        return Err("network".into());
    }
    if c.latest.is_empty() {
        return Err("noversion".into());
    }
    c.has_update = newer(&c.latest, current);
    Ok(c)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Step {
    #[default]
    Idle,
    Download(f32),
    Extract,
    Copy,
}

/// Download the release zip and install it over the program folder. Running exes are renamed
/// to `*.old` first (Windows allows renaming a running image) and removed on the next start.
pub fn apply(c: &Check, step: Arc<Mutex<Step>>) -> Result<String, String> {
    let (name, url, size) = c.asset.clone().ok_or("noasset")?;
    if !host_ok(&url) {
        return Err("network".into());
    }
    let tmp = std::env::temp_dir().join(format!("prism-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|_| "network")?;
    let zip = tmp.join(&name);
    *step.lock().unwrap() = Step::Download(0.0);
    let mut child = hide(Command::new(curl()).args(["-sfL", "--proto", "=https", "-H", "User-Agent: prism-updater", "-o"]).arg(&zip).arg(&url))
        .spawn()
        .map_err(|_| "network")?;
    loop {
        if let Ok(Some(st)) = child.try_wait() {
            if !st.success() {
                return Err("network".into());
            }
            break;
        }
        if size > 0 {
            let got = std::fs::metadata(&zip).map(|m| m.len()).unwrap_or(0);
            *step.lock().unwrap() = Step::Download(got as f32 / size as f32);
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    *step.lock().unwrap() = Step::Extract;
    let out = tmp.join("x");
    std::fs::create_dir_all(&out).map_err(|_| "extract")?;
    let tar = std::env::var_os("SystemRoot").map(|s| PathBuf::from(s).join("System32\\tar.exe")).filter(|p| p.exists()).unwrap_or_else(|| "tar".into());
    let _ = hide(Command::new(tar).arg("-xf").arg(&zip).arg("-C").arg(&out)).status();
    let src = find_root(&out).ok_or("layout")?;
    let id = std::fs::read_to_string(src.join("prism.app.json")).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&id).unwrap_or_default();
    if v["name"].as_str() != Some(EXPECT_NAME) || !src.join("prism-player.exe").exists() {
        return Err("notprism".into());
    }
    *step.lock().unwrap() = Step::Copy;
    let dst = crate::settings::exe_dir();
    copy_over(&src, &dst).map_err(|_| "copy")?;
    let _ = std::fs::remove_dir_all(&tmp);
    let ver = v["version"].as_str().unwrap_or(&c.latest).to_string();
    // installed by Setup.exe → keep the version Windows shows (tools/installer.nsi writes this key)
    if dst.join("uninstall.exe").is_file() {
        let _ = hide(Command::new("reg").args(["add", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\PrismMedia", "/v", "DisplayVersion", "/d", &ver, "/f"])).status();
    }
    Ok(ver)
}

fn find_root(dir: &Path) -> Option<PathBuf> {
    if dir.join("prism.app.json").exists() {
        return Some(dir.to_path_buf());
    }
    let subs: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().filter(|e| e.path().is_dir()).collect();
    for s in subs {
        if let Some(r) = find_root(&s.path()) {
            return Some(r);
        }
    }
    None
}

fn copy_over(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let name = e.file_name();
        if name == "prism.config.json" {
            continue;
        }
        let to = dst.join(&name);
        if e.path().is_dir() {
            copy_over(&e.path(), &to)?;
        } else {
            if to.exists() {
                let old = to.with_extension(format!("{}.old", to.extension().and_then(|x| x.to_str()).unwrap_or("")));
                let _ = std::fs::remove_file(&old);
                if std::fs::rename(&to, &old).is_err() {
                    let _ = std::fs::remove_file(&to);
                }
            }
            std::fs::copy(e.path(), &to)?;
        }
    }
    Ok(())
}

/// Remove `*.old` leftovers from a previous update.
pub fn cleanup_old() {
    fn walk(d: &Path) {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p);
                } else if p.extension().is_some_and(|x| x == "old") {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
    }
    walk(&crate::settings::exe_dir());
}

/// Start the program again (fresh exe) and leave.
pub fn relaunch() -> ! {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).spawn();
    }
    std::process::exit(0)
}
