use crate::sqlite::Db;
use std::{
    collections::HashSet,
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    path::Path,
    time::Duration,
};
use windows::Win32::{Foundation::CloseHandle, System::Diagnostics::ToolHelp::*};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Transfer {
    pub source: &'static str,
    pub id: String,
    pub name: String,
    pub bytes: u64,
    pub total: u64,
    pub speed: u64,
    pub eta: Option<u64>,
    pub paused: bool,
}
impl Transfer {
    pub fn fraction(&self) -> Option<f32> {
        (self.total > 0).then(|| (self.bytes as f32 / self.total as f32).min(1.))
    }
}
#[derive(Default)]
pub struct Snapshot {
    pub rows: Vec<Transfer>,
    pub available: [bool; 3],
}

fn running() -> HashSet<String> {
    let mut out = HashSet::new();
    unsafe {
        let Ok(h) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(h, &mut p).is_ok();
        while more {
            let n = p.szExeFile.iter().position(|v| *v == 0).unwrap_or(p.szExeFile.len());
            out.insert(String::from_utf16_lossy(&p.szExeFile[..n]).to_ascii_lowercase());
            more = Process32NextW(h, &mut p).is_ok();
        }
        let _ = CloseHandle(h);
    }
    out
}
fn browser(db: &Db, source: &'static str, profile: &str) -> Option<Vec<Transfer>> {
    let data = db.rows(c"SELECT id, target_path, received_bytes, total_bytes FROM downloads WHERE state = 0 ORDER BY id DESC LIMIT 32", 0)?;
    Some(
        data.into_iter()
            .filter_map(|row| {
                let [id, path, received, size] = row.as_slice() else { return None };
                let name = Path::new(path).file_name()?.to_string_lossy().chars().take(150).collect();
                let bytes = received.parse().ok()?;
                let total = size.parse().unwrap_or(0);
                if total > 0 && bytes >= total {
                    return None;
                }
                Some(Transfer { source, name, id: format!("{source}/{profile}/{id}"), bytes, total, ..Default::default() })
            })
            .collect(),
    )
}
fn steam(text: &str) -> Option<Transfer> {
    let field = |key| smooth_core::feeds::vdf(text, key).first().copied();
    let flags: u32 = field("StateFlags")?.parse().ok()?;
    let paused = flags & 512 != 0;
    if !paused && flags & (1024 | 1048576) == 0 {
        return None;
    }
    let bytes = field("BytesDownloaded")?.parse().ok()?;
    let total = field("BytesToDownload")?.parse().ok()?;
    if total > 0 && bytes >= total {
        return None;
    }
    Some(Transfer { source: "Steam", id: format!("Steam/{}", field("appid")?), name: field("name")?.chars().take(150).collect(), bytes, total, paused, ..Default::default() })
}
fn qbit() -> Option<Vec<u8>> {
    let addr = SocketAddr::from(([127, 0, 0, 1], 8080));
    let timeout = Duration::from_millis(500);
    let mut stream = TcpStream::connect_timeout(&addr, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    stream.write_all(b"GET /api/v2/torrents/info?filter=incomplete&limit=32 HTTP/1.0\r\nHost: 127.0.0.1:8080\r\nConnection: close\r\n\r\n").ok()?;
    let mut data = Vec::new();
    let mut buf = [0; 8192];
    let start = std::time::Instant::now();
    while data.len() < 1024 * 1024 && start.elapsed() < Duration::from_secs(2) {
        let n = stream.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
    }
    let body = data.windows(4).position(|w| w == b"\r\n\r\n")?;
    if !data.starts_with(b"HTTP/1.") || data.get(8..13)? != b" 200 " {
        return None;
    }
    Some(data.split_off(body + 4))
}
pub fn scan(enabled: [bool; 3]) -> (Snapshot, Option<Vec<u8>>) {
    let mut result = Snapshot::default();
    let apps = running();
    if enabled[0] {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            for (exe, source, root) in
                [("msedge.exe", "Edge", r"Microsoft\Edge\User Data"), ("chrome.exe", "Chrome", r"Google\Chrome\User Data"), ("brave.exe", "Brave", r"BraveSoftware\Brave-Browser\User Data")]
            {
                if !apps.contains(exe) {
                    continue;
                }
                for dir in std::fs::read_dir(Path::new(&local).join(root)).into_iter().flatten().flatten() {
                    let profile = dir.file_name().to_string_lossy().into_owned();
                    if profile != "Default" && !profile.starts_with("Profile ") {
                        continue;
                    }
                    if let Some(rows) = Db::open(&dir.path().join("History")).and_then(|db| browser(&db, source, &profile)) {
                        result.available[0] = true;
                        result.rows.extend(rows);
                    }
                }
            }
        }
    }
    if enabled[1] && apps.contains("steam.exe") {
        for root in crate::apps::steam_libs() {
            let Ok(dir) = std::fs::read_dir(root.join("steamapps")) else { continue };
            result.available[1] = true;
            for file in dir.flatten() {
                let n = file.file_name().to_string_lossy().into_owned();
                if !n.starts_with("appmanifest_") || !n.ends_with(".acf") || !file.metadata().is_ok_and(|m| m.len() < 2_000_000) {
                    continue;
                }
                if let Some(row) = std::fs::read_to_string(file.path()).ok().and_then(|t| steam(&t)) {
                    result.rows.push(row);
                }
            }
        }
    }
    let json = if enabled[2] && apps.contains("qbittorrent.exe") { qbit() } else { None };
    (result, json)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chromium_active_only_and_unknown_totals() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        db.rows(c"CREATE TEMP TABLE downloads(id,target_path,state,received_bytes,total_bytes)", 0).unwrap();
        db.rows(c"INSERT INTO downloads VALUES(1,'a/b.zip',0,60,100),(2,'live',0,20,-1),(3,'done',1,100,100),(4,'cancelled',2,10,80)", 0).unwrap();
        let list = browser(&db, "Edge", "test").unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].fraction(), None);
        assert_eq!(list[1].name, "b.zip");
        assert_eq!(list[1].fraction(), Some(0.6));
        db.rows(c"UPDATE downloads SET state=1", 0).unwrap();
        assert!(browser(&db, "Edge", "test").unwrap().is_empty());
    }
    #[test]
    fn steam_paused_resumed_and_finished() {
        let data = "\"appid\" \"42\"\n\"name\" \"Demo\"\n\"BytesDownloaded\" \"25\"\n\"BytesToDownload\" \"50\"\n\"StateFlags\" \"512\"";
        assert!(steam(data).unwrap().paused);
        let resumed = data.replace("512", "1048576");
        assert!(!steam(&resumed).unwrap().paused);
        assert!(steam(&resumed.replace("25", "50")).is_none());
        assert!(steam(&data.replace("512", "4")).is_none());
    }
}
