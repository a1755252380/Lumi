//! 只读酷狗本机 KRC，使用客户端原生时间戳，避免跨来源歌词偏移。
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use crate::lyrics::{Lyrics, normalized, parse_krc, romanized, song_identity};

const LIMIT: usize = 2 * 1024 * 1024;
const KEY: [u8; 16] = [
    0x40, 0x47, 0x61, 0x77, 0x5e, 0x32, 0x74, 0x47, 0x51, 0x36, 0x31, 0x2d, 0xce, 0xd2, 0x6e, 0x69,
];

fn decode(bytes: &[u8]) -> Option<String> {
    if bytes.len() > LIMIT {
        return None;
    }
    let bytes = bytes
        .strip_prefix(b"krc1")?
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ KEY[i % KEY.len()])
        .collect::<Vec<_>>();
    let mut raw = String::new();
    flate2::read::ZlibDecoder::new(bytes.as_slice())
        .take(LIMIT as u64 + 1)
        .read_to_string(&mut raw)
        .ok()?;
    (raw.len() <= LIMIT).then_some(raw)
}

fn header<'a>(raw: &'a str, key: &str) -> Option<&'a str> {
    let prefix = format!("[{key}:");
    raw.lines()
        .find_map(|line| {
            line.trim_start_matches('\u{feff}')
                .strip_prefix(&prefix)?
                .strip_suffix(']')
        })
        .map(str::trim)
}

fn without_alias(title: &str) -> &str {
    static ALIAS: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    static VERSION: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let alias = ALIAS
        .get_or_init(|| regex::Regex::new(r"\s*[(（\[【]([^()（）\[\]【】]*)[)）\]】]\s*$").unwrap());
    let version = VERSION.get_or_init(|| {
        regex::Regex::new(
            r"(?i)live|remix|mix|ver\b|version|edit|acoustic|inst|伴奏|现场|混音|版|demo|cover|翻唱|remaster|演唱会|\bdj\b",
        )
        .unwrap()
    });
    match alias.captures(title) {
        Some(c) if !c[1].trim().is_empty() && !version.is_match(&c[1]) => {
            title[..c.get(0).unwrap().start()].trim_end()
        }
        _ => title,
    }
}

fn select(raw: &str, title: &str, artist: &str, duration: f64) -> Option<Lyrics> {
    let mut lyrics = parse_krc(raw);
    if !lyrics.synced {
        return None;
    }
    if header(raw, "ti").filter(|s| !s.is_empty()).is_some_and(|s| {
        song_identity(s, artist).0 != song_identity(title, artist).0
            && song_identity(without_alias(s), artist).0
                != song_identity(without_alias(title), artist).0
    }) {
        let credit = normalized(&format!("{title} - {artist}"));
        if !lyrics
            .lines
            .first()
            .is_some_and(|line| line.t <= 1.0 && normalized(&line.text) == credit)
        {
            return None;
        }
    }
    if let Some(singer) = header(raw, "ar").filter(|s| !s.is_empty()) {
        let expected = song_identity(title, artist).1;
        let singers = song_identity(header(raw, "ti").unwrap_or(title), singer).1;
        if singers.is_empty() || !singers.iter().all(|s| expected.contains(s)) {
            return None;
        }
    }
    if duration > 0.0 {
        if let Some(total) = header(raw, "total").and_then(|s| s.parse::<u32>().ok()) {
            if total > 0 && (total as f64 / 1000.0 - duration).abs() > 2.0 {
                return None;
            }
        }
    }
    let offset = header(raw, "offset")
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or_default() as f32
        / 1000.0;
    for line in &mut lyrics.lines {
        line.t = (line.t + offset).max(0.0);
    }
    Some(lyrics)
}

fn directory_from_ini(bytes: &[u8]) -> Option<PathBuf> {
    let text = if let Some(bytes) = bytes.strip_prefix(&[0xff, 0xfe]) {
        String::from_utf16(
            &bytes
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect::<Vec<_>>(),
        )
        .ok()?
    } else {
        String::from_utf8(bytes.to_vec()).ok()?
    };
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim().eq_ignore_ascii_case("LyricPath") && !value.trim().is_empty())
            .then(|| PathBuf::from(value.trim()))
    })
}

fn read_directory(root: &Path, title: &str, artist: &str, duration: f64) -> Option<Lyrics> {
    let identity = song_identity(title, artist);
    if identity.1.is_empty() {
        return None;
    }
    static SUFFIX: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let suffix =
        SUFFIX.get_or_init(|| regex::Regex::new(r"(?i)-[0-9a-f]{32}(?:-[0-9a-f]+){0,2}$").unwrap());
    let mut files = fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            if !path.extension()?.eq_ignore_ascii_case("krc") {
                return None;
            }
            let filename = suffix.replace(path.file_stem()?.to_str()?, "");
            let (singer, name) = filename.split_once(" - ")?;
            if song_identity(name, singer) != identity {
                return None;
            }
            let meta = entry.metadata().ok()?;
            (meta.is_file() && meta.len() <= LIMIT as u64).then_some((
                meta.modified().ok(),
                name.to_owned(),
                singer.to_owned(),
                path,
            ))
        })
        .collect::<Vec<_>>();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let mut fallback = None;
    let mut transliterated = None;
    for (_, name, singer, path) in files {
        let raw = (|| {
            let mut bytes = Vec::new();
            fs::File::open(path)
                .ok()?
                .take(LIMIT as u64 + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            decode(&bytes)
        })();
        let Some(raw) = raw else {
            continue;
        };
        let Some(candidate) = select(&raw, &name, &singer, duration) else {
            continue;
        };
        if romanized(title, &candidate) {
            if transliterated.is_none() {
                transliterated = Some(candidate);
            }
            continue;
        }
        if duration <= 0.0
            || header(&raw, "total")
                .and_then(|s| s.parse::<u32>().ok())
                .is_some_and(|total| total > 0)
        {
            return Some(candidate);
        }
        if fallback.is_none() {
            fallback = Some(candidate);
        }
    }
    fallback.or(transliterated)
}

pub fn read(title: &str, artist: &str, duration: f64) -> Option<Lyrics> {
    if title.trim().is_empty() || artist.trim().is_empty() {
        return None;
    }
    let ini = PathBuf::from(std::env::var_os("APPDATA")?).join("KuGou8/KuGou.ini");
    let root = fs::File::open(ini)
        .ok()
        .and_then(|file| {
            let mut bytes = Vec::new();
            file.take(65537).read_to_end(&mut bytes).ok()?;
            if bytes.len() > 65536 {
                return None;
            }
            directory_from_ini(&bytes)
        })
        .unwrap_or_else(|| {
            PathBuf::from(format!(
                "{}\\KuGou\\Lyric",
                std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
            ))
        });
    read_directory(&root, title, artist, duration)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translated_alias_in_the_lyric_header_still_matches_but_versions_do_not() {
        let krc = |ti: &str| {
            format!(
                "[ar:尹美莱/Tiger JK/Bizzy]\n[ti:{ti}]\n[total:0]\n[offset:0]\n[819,3016]<0,328,0>ANGEL (天使) - 尹美莱/Tiger JK/Bizzy\n[15670,1288]<0,205,0>You will always be my\n[20000,1500]<0,300,0>넌 나의 ANGEL"
            )
        };
        assert!(select(&krc("ANGEL (天使)"), "Angel", "尹美莱、Tiger JK、Bizzy", 255.0).is_some());
        assert!(select(&krc("ANGEL"), "Angel", "尹美莱、Tiger JK、Bizzy", 255.0).is_some());
        for other in [
            "ANGEL (Live)",
            "ANGEL (Remix)",
            "ANGEL (伴奏)",
            "ANGEL (现场版)",
            "Devil (天使)",
        ] {
            assert!(select(&krc(other), "Angel", "尹美莱、Tiger JK、Bizzy", 255.0).is_none());
        }
    }
}
