use smooth_core::search::encode;
use smooth_platform::{media::Track, web};

#[derive(Clone, PartialEq, Eq)]
pub struct Song {
    title: String,
    artist: String,
    seconds: u32,
}
impl Song {
    pub fn from(t: &Track) -> Option<Self> {
        let title = t.title.trim();
        let artist = if t.app.contains("AppleMusic") { t.artist.split('—').next().unwrap_or_default() } else { &t.artist }.trim();
        if title.is_empty() || artist.is_empty() || title.len() > 512 || artist.len() > 512 || !(1.0..=86400.).contains(&t.duration) {
            return None;
        }
        Some(Self { title: title.into(), artist: artist.into(), seconds: t.duration.round() as u32 })
    }
    pub fn lookup(&self) -> Result<Vec<Line>, &'static str> {
        let artist = self.artist.split(" feat. ").next().unwrap_or_default().split(" & ").next().unwrap_or_default().split(", ").next().unwrap_or_default();
        let title = self.title.split(" (feat.").next().unwrap_or_default().split(" [feat.").next().unwrap_or_default();
        let url = format!("https://lrclib.net/api/search?track_name={}&artist_name={}", encode(title), encode(artist));
        let bytes = web::fetch(&url, 2 * 1024 * 1024, |_| {}).map_err(|_| "Could not reach LRCLIB")?;
        let data: Vec<serde_json::Value> = serde_json::from_slice(&bytes).map_err(|_| "Unexpected lyrics format")?;
        self.choose(&data)
    }
    fn choose(&self, data: &[serde_json::Value]) -> Result<Vec<Line>, &'static str> {
        let norm = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
        let title = norm(&self.title);
        let artist = norm(self.artist.split(" feat. ").next().unwrap_or_default().split(" & ").next().unwrap_or_default().split(", ").next().unwrap_or_default());
        let best = data
            .iter()
            .filter_map(|d| {
                let diff = (d["duration"].as_f64()? - self.seconds as f64).abs();
                if diff > 2.5 || !norm(d["artistName"].as_str()?).contains(&artist) {
                    return None;
                }
                let name = norm(d["trackName"].as_str()?);
                if name != title && !title.starts_with(&(name.clone() + "feat")) && !name.starts_with(&(title.clone() + "feat")) {
                    return None;
                }
                Some(((d["syncedLyrics"].as_str().is_none(), name != title, (diff * 1000.) as u32), d))
            })
            .min_by_key(|r| r.0)
            .ok_or("No matching recording")?
            .1;
        if best["instrumental"].as_bool() == Some(true) {
            return Err("Instrumental track");
        }
        let lines = parse(best["syncedLyrics"].as_str().unwrap_or_default());
        if lines.is_empty() {
            Err("No timed lyrics for this recording")
        } else {
            Ok(lines)
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Line {
    pub ms: u64,
    pub text: String,
}

pub fn parse(src: &str) -> Vec<Line> {
    let mut rows = Vec::new();
    let mut offset = 0i64;
    for raw in src.lines().take(4000) {
        let mut s = raw.trim_start_matches('\u{feff}').trim();
        if let Some(v) = s.strip_prefix("[offset:").and_then(|v| v.strip_suffix(']')) {
            offset = v.trim().parse::<i64>().unwrap_or(0).clamp(-60000, 60000);
            continue;
        }
        let mut times = vec![];
        while let Some((tag, tail)) = s.strip_prefix('[').and_then(|v| v.split_once(']')) {
            let Some((m, sec)) = tag.split_once(':') else { break };
            let (Ok(minutes), Ok(seconds)) = (m.parse::<u64>(), sec.parse::<f64>()) else { break };
            if minutes > 1440 || !(0.0..60.).contains(&seconds) || times.len() >= 16 {
                break;
            }
            times.push(minutes * 60000 + (seconds * 1000.).round() as u64);
            s = tail.trim_start();
        }
        for ms in times {
            if rows.len() >= 4000 {
                break;
            }
            rows.push(Line { ms, text: s.chars().take(512).collect() });
        }
    }
    for row in &mut rows {
        row.ms = row.ms.saturating_add_signed(-offset);
    }
    rows.sort_by_key(|r| r.ms);
    if rows.iter().all(|r| r.text.is_empty()) {
        rows.clear();
    }
    let mut timed: Vec<Line> = Vec::with_capacity(rows.len());
    for mut row in rows {
        if let Some(last) = timed.last() {
            if last.text != "..." && !row.text.is_empty() && row.ms - last.ms >= 12000 {
                timed.push(Line { ms: last.ms + 6000, text: "...".into() });
            }
        } else if row.ms >= 4000 {
            timed.push(Line { ms: 0, text: "...".into() });
        }
        if row.text.is_empty() {
            row.text = "...".into();
        }
        timed.push(row);
    }
    timed
}

pub fn index(lines: &[Line], now: f64) -> Option<usize> {
    lines.partition_point(|l| l.ms <= (now * 1000.) as u64).checked_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shows_intro_gaps_and_explicit_silences() {
        let lines = parse("[00:04.0]one\n[00:19]two\n[00:22.0]");
        assert_eq!(lines.iter().map(|l| (l.ms, l.text.as_str())).collect::<Vec<_>>(), [(0, "..."), (4000, "one"), (10000, "..."), (19000, "two"), (22000, "...")]);
    }
    #[test]
    fn timestamps_support_offsets_multiple_tags_and_seeking_backwards() {
        let rows = parse("[ar:Demo]\n[00:06.30][00:02.340]Second\n[00:01.2]First\n[00:08.00]\n[offset:+100]\n[90:61]Invalid");
        assert_eq!(rows.len(), 4);
        assert_eq!(index(&rows, 1.), None);
        assert_eq!(index(&rows, 1.1), Some(0));
        assert_eq!(index(&rows, 6.21), Some(2));
        assert_eq!(index(&rows, 2.24), Some(1));
        assert_eq!(index(&rows, 7.91), Some(3));
        assert!(parse("plain text\n[00:00.0]").is_empty());
    }

    #[test]
    #[ignore = "requires a playing Apple Music session and explicit lookup opt-in"]
    fn live_apple_session() {
        use std::{
            sync::{mpsc, Arc},
            time::Duration,
        };
        let (tx, rx) = mpsc::channel();
        let _cmd = smooth_platform::media::start(
            Arc::new(move |v| {
                let _ = tx.send(v);
            }),
            Arc::new(|_| {}),
        );
        let t = rx.recv_timeout(Duration::from_secs(7)).unwrap().unwrap();
        assert!(t.app.contains("AppleMusic"));
        assert_ne!(t.key, 0);
        let song = Song::from(&t).unwrap();
        println!("Apple Music playing={} artwork={} timeline={} seek={}", t.playing, t.cover.is_some(), t.duration > 0., t.can_seek);
        if std::env::var("SMOOTH_TEST_LRCLIB").as_deref() == Ok("once") {
            let rows = match song.lookup() {
                Ok(v) => v,
                Err(e) => {
                    println!("lookup outcome: {e}");
                    return;
                }
            };
            let now = t.now();
            println!("timed rows={} current={} upcoming={}", rows.len(), index(&rows, now).is_some(), rows.last().unwrap().ms > (now * 1000.) as u64);
        }
    }
}
