//! 只读解析汽水 3.7 媒体缓存中的原生歌词；不读取登录配置或音频。
use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use crate::lyrics::song_identity;

fn le(data: &[u8], offset: usize, n: usize) -> Option<usize> {
    Some(
        data.get(offset..offset.checked_add(n)?)?
            .iter()
            .enumerate()
            .fold(0, |v, (i, b)| v | ((*b as usize) << (8 * i))),
    )
}

fn entries(data: &[u8]) -> Option<Vec<&[u8]>> {
    if le(data, 24, 4)? != 0xbeefc0de || le(data, 28, 4)? != 2 {
        return None;
    }
    let size = le(data, 48, 4)?;
    if !size.is_power_of_two() || !(512..=65536).contains(&size) {
        return None;
    }
    if le(data, size + 24, 4)? != 0xbeefc0de || le(data, size + 28, 4)? != 2 {
        return None;
    }
    let meta = if le(data, 152, 8)? > le(data, size + 152, 8)? {
        0
    } else {
        size
    };
    let mut pending = vec![le(data, meta + 136, 8)?];
    let mut visited = HashSet::new();
    let mut result = Vec::new();
    let pages = data.len() / size;
    while let Some(page) = pending.pop() {
        if !visited.insert(page) || visited.len() > pages {
            return None;
        }
        let base = page.checked_mul(size)?;
        let bytes = data.get(base..base.checked_add(size)?)?;
        if le(bytes, 0, 8)? != page {
            return None;
        }
        let flags = le(bytes, 18, 2)?;
        if flags != 1 && flags != 2 {
            return None;
        }
        let lower = le(bytes, 20, 2)?;
        if lower % 2 != 0 || lower > size - 24 {
            return None;
        }
        for i in 0..lower / 2 {
            let node = 24 + le(bytes, 24 + i * 2, 2)?;
            let len = le(bytes, node, 4)?;
            let flags_node = le(bytes, node + 4, 2)?;
            let key = le(bytes, node + 6, 2)?;
            if flags == 1 {
                pending.push(len | (flags_node << 32));
                continue;
            }
            if flags_node & 6 != 0 {
                continue;
            }
            if len > 2 * 1024 * 1024 {
                continue;
            }
            let start = node.checked_add(8 + key)?;
            let value = if flags_node == 1 {
                let page = le(bytes, start, 8)?;
                let start = page.checked_mul(size)?;
                if le(data, start, 8)? != page || le(data, start + 18, 2)? != 4 {
                    return None;
                }
                let count = le(data, start + 20, 4)?;
                if len > count.checked_mul(size)?.checked_sub(24)? {
                    return None;
                }
                data.get(start + 24..(start + 24).checked_add(len)?)?
            } else if flags_node == 0 {
                bytes.get(start..start.checked_add(len)?)?
            } else {
                return None;
            };
            result.push(value);
        }
    }
    Some(result)
}

struct Decoder<'a> {
    data: &'a [u8],
    pos: usize,
    records: HashMap<i32, Vec<String>>,
    two: HashSet<i32>,
    budget: usize,
}

impl<'a> Decoder<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let b = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(b)
    }
    fn number(&mut self, n: usize) -> Option<u64> {
        Some(
            self.take(n)?
                .iter()
                .fold(0, |v, b| (v << 8) | *b as u64),
        )
    }
    fn string(&mut self, n: usize) -> Option<Value> {
        Some(Value::String(
            std::str::from_utf8(self.take(n)?).ok()?.into(),
        ))
    }
    fn record(&mut self, id: i32, depth: usize) -> Option<Value> {
        let keys = self.records.get(&id)?.clone();
        let mut map = Map::new();
        for key in keys {
            map.insert(key, self.value(depth + 1)?);
        }
        Some(Value::Object(map))
    }
    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > 64 || self.budget == 0 {
            return None;
        }
        self.budget -= 1;
        let t = self.number(1)? as u8;
        match t {
            0x40..=0x7f if self.records.contains_key(&((t - 0x40) as i32)) => {
                let mut id = (t - 0x40) as i32;
                if self.two.contains(&id) {
                    let high = self.number(1)? as i32;
                    id = if id < 32 {
                        -((high << 5) + id)
                    } else {
                        (high << 5) + id
                    };
                }
                self.record(id, depth)
            }
            0x00..=0x7f => Some(Value::from(t)),
            0xe0..=0xff => Some(Value::from(t as i8)),
            0xc0 => Some(Value::Null),
            0xc2 => Some(Value::Bool(false)),
            0xc3 => Some(Value::Bool(true)),
            0xa0..=0xbf => self.string((t & 31) as usize),
            0xd9..=0xdb => {
                let n = self.number(1 << (t - 0xd9))? as usize;
                self.string(n)
            }
            0xcc..=0xcf => Some(Value::from(self.number(1 << (t - 0xcc))?)),
            0xd0..=0xd3 => {
                let n = 1usize << (t - 0xd0);
                let v = self.number(n)?;
                Some(Value::from(((v << (64 - n * 8)) as i64) >> (64 - n * 8)))
            }
            0xca => {
                let v = f32::from_bits(self.number(4)? as u32);
                serde_json::Number::from_f64(v as f64).map(Value::Number)
            }
            0xcb => {
                let v = f64::from_bits(self.number(8)?);
                serde_json::Number::from_f64(v).map(Value::Number)
            }
            0x90..=0x9f | 0xdc | 0xdd => {
                let n = if t < 0xa0 {
                    (t & 15) as usize
                } else {
                    self.number(if t == 0xdc { 2 } else { 4 })? as usize
                };
                if n > self.budget {
                    return None;
                }
                let mut a = Vec::new();
                for _ in 0..n {
                    a.push(self.value(depth + 1)?);
                }
                Some(Value::Array(a))
            }
            0x80..=0x8f | 0xde | 0xdf => {
                let n = if t < 0x90 {
                    (t & 15) as usize
                } else {
                    self.number(if t == 0xde { 2 } else { 4 })? as usize
                };
                if n > self.budget / 2 {
                    return None;
                }
                let mut map = Map::new();
                for _ in 0..n {
                    let key = self.value(depth + 1)?.as_str()?.to_string();
                    map.insert(key, self.value(depth + 1)?);
                }
                Some(Value::Object(map))
            }
            0xd4 | 0xd5 => {
                let kind = self.number(1)?;
                let first = self.number(1)? as i32;
                if kind == 0 && t == 0xd4 {
                    return Some(Value::Null);
                }
                if kind != 0x72 {
                    return None;
                }
                let first = first & 63;
                let id = if t == 0xd5 {
                    let high = self.number(1)? as i32;
                    self.two.insert(first);
                    if first < 32 {
                        -((high << 5) + first)
                    } else {
                        (high << 5) + first
                    }
                } else {
                    first
                };
                let keys = self
                    .value(depth + 1)?
                    .as_array()?
                    .iter()
                    .map(|v| v.as_str().map(str::to_string))
                    .collect::<Option<Vec<_>>>()?;
                self.records.insert(id, keys);
                self.record(id, depth)
            }
            _ => None,
        }
    }
}

fn decode(data: &[u8]) -> Option<Value> {
    let mut d = Decoder {
        data,
        pos: 0,
        records: HashMap::new(),
        two: HashSet::new(),
        budget: 200_000,
    };
    let v = d.value(0)?;
    (d.pos == data.len()).then_some(v)
}

fn select(value: &Value, title: &str, artist: &str, duration: f64) -> Option<String> {
    let detail = value.pointer("/info/mediaDetail")?;
    let track = detail.get("playable")?;
    let identity = song_identity(title, artist);
    let artists = track
        .get("artists")?
        .as_array()?
        .iter()
        .map(|v| v.get("name")?.as_str())
        .collect::<Option<Vec<_>>>()?
        .join(",");
    if identity.1.is_empty() || song_identity(track.get("name")?.as_str()?, &artists) != identity {
        return None;
    }
    let actual = track.get("duration")?.as_f64()? / 1000.0;
    if duration > 0.0 && (actual - duration).abs() > 2.0 {
        return None;
    }
    let lyric = detail.get("lyrics")?;
    if !matches!(lyric.get("type")?.as_str()?, "krc" | "lrc") {
        return None;
    }
    lyric
        .get("content")?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn path() -> Option<std::path::PathBuf> {
    Some(
        std::path::PathBuf::from(std::env::var_os("APPDATA")?)
            .join("SodaMusic/LunaCacheV2/entries.db"),
    )
}

pub fn fingerprint() -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(path()?).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Miss {
    Missing,
    TooLarge,
    Busy,
    Format,
    NoMatch,
}

impl Miss {
    pub fn label(self) -> &'static str {
        match self {
            Self::Missing => "缓存文件不存在",
            Self::TooLarge => "缓存文件超过上限",
            Self::Busy => "汽水正在写入",
            Self::Format => "缓存格式无法识别",
            Self::NoMatch => "缓存中暂无此歌歌词",
        }
    }
}

const LIMIT: u64 = 1024 * 1024 * 1024;

struct Snapshot {
    map: memmap2::Mmap,
}

impl Snapshot {
    fn open(file: &std::fs::File) -> Option<Self> {
        Some(Self {
            map: unsafe { memmap2::Mmap::map(file) }.ok()?,
        })
    }
    fn bytes(&self) -> &[u8] {
        &self.map
    }
}

pub fn read_detail(title: &str, artist: &str, duration: f64) -> Result<String, Miss> {
    read_detail_at(&path().ok_or(Miss::Missing)?, title, artist, duration)
}

fn read_detail_at(
    path: &std::path::Path,
    title: &str,
    artist: &str,
    duration: f64,
) -> Result<String, Miss> {
    let file = std::fs::File::open(path).map_err(|_| Miss::Missing)?;
    let len = file.metadata().map_err(|_| Miss::Missing)?.len();
    if len > LIMIT {
        return Err(Miss::TooLarge);
    }
    if len == 0 {
        return Err(Miss::Format);
    }
    let snapshot = Snapshot::open(&file).ok_or(Miss::Busy)?;
    let data = snapshot.bytes();
    let size = le(data, 48, 4).ok_or(Miss::Format)?;
    if !(512..=65536).contains(&size) {
        return Err(Miss::Format);
    }
    let headers = data.get(..size * 2).ok_or(Miss::Format)?.to_vec();
    let changed = || data.get(..headers.len()) != Some(&headers[..]);
    let Some(entries) = entries(data) else {
        return Err(if changed() {
            Miss::Busy
        } else {
            Miss::Format
        });
    };
    let needle = title_needle(title);
    let found = entries
        .into_iter()
        .filter(|entry| needle.as_ref().is_none_or(|needle| needle.is_match(entry)))
        .find_map(|entry| select(&decode(entry)?, title, artist, duration));
    if changed() {
        return Err(Miss::Busy);
    }
    found.ok_or(Miss::NoMatch)
}

fn title_needle(title: &str) -> Option<regex::bytes::Regex> {
    let name = song_identity(title, "").0;
    let parts: Vec<_> = name
        .chars()
        .take(5)
        .map(|c| match c {
            'i' => "[iİ]".to_owned(),
            _ => regex::escape(&c.to_string()),
        })
        .collect();
    if parts.len() < 2 {
        return None;
    }
    regex::bytes::RegexBuilder::new(&parts.join("(?s-u:.*?)"))
        .case_insensitive(true)
        .build()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duet_order_is_not_a_different_recording() {
        let v = serde_json::json!({"info":{"mediaDetail":{"playable":{"name":"合唱","artists":[{"name":"甲"},{"name":"乙"}],"duration":120000},"lyrics":{"type":"krc","content":"[1000,500]<0,500,0>词"}}}});
        assert!(select(&v, "合唱", "乙/甲", 120.0).is_some());
        for artist in ["甲", "甲/丙", ""] {
            assert!(select(&v, "合唱", artist, 120.0).is_none());
        }
    }
}
