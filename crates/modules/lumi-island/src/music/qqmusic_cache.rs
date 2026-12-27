//! 只读 QQ 音乐本机 `QQMusicLyricNew` 加密 QRC 缓存，优先使用客户端原生逐字歌词与译文，
//! 避免在线搜索在无时长信息时误命中片段版或错位版本。
use std::{
    cmp::Reverse,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use crate::lyrics::{Lyrics, lyrics_from_text, merge_translations, parse_lrc, romanized, song_identity};

const LIMIT: usize = 2 * 1024 * 1024;
const MIN_FULL_DURATION_SECS: u32 = 60;
const QRC_MAGIC_HEADER: &[u8] = b"[offset:0]\n";
const QRC_KEY: &[u8; 24] = b"!@#)(*$%123ZXC!@!@#)(NHL";

/// QMC1 128 字节静态异或表（本地 QRC 第一层解密）。
const PRIVKEY: [u8; 128] = [
    0xc3, 0x4a, 0xd6, 0xca, 0x90, 0x67, 0xf7, 0x52, 0xd8, 0xa1, 0x66, 0x62, 0x9f, 0x5b, 0x09, 0x00,
    0xc3, 0x5e, 0x95, 0x23, 0x9f, 0x13, 0x11, 0x7e, 0xd8, 0x92, 0x3f, 0xbc, 0x90, 0xbb, 0x74, 0x0e,
    0xc3, 0x47, 0x74, 0x3d, 0x90, 0xaa, 0x3f, 0x51, 0xd8, 0xf4, 0x11, 0x84, 0x9f, 0xde, 0x95, 0x1d,
    0xc3, 0xc6, 0x09, 0xd5, 0x9f, 0xfa, 0x66, 0xf9, 0xd8, 0xf0, 0xf7, 0xa0, 0x90, 0xa1, 0xd6, 0xf3,
    0xc3, 0xf3, 0xd6, 0xa1, 0x90, 0xa0, 0xf7, 0xf0, 0xd8, 0xf9, 0x66, 0xfa, 0x9f, 0xd5, 0x09, 0xc6,
    0xc3, 0x1d, 0x95, 0xde, 0x9f, 0x84, 0x11, 0xf4, 0xd8, 0x51, 0x3f, 0xaa, 0x90, 0x3d, 0x74, 0x47,
    0xc3, 0x0e, 0x74, 0xbb, 0x90, 0xbc, 0x3f, 0x92, 0xd8, 0x7e, 0x11, 0x13, 0x9f, 0x23, 0x95, 0x5e,
    0xc3, 0x00, 0x09, 0x5b, 0x9f, 0x62, 0x66, 0xa1, 0xd8, 0x52, 0xf7, 0x67, 0x90, 0xca, 0xd6, 0x4a,
];

const IP: [u8; 64] = [
    58, 50, 42, 34, 26, 18, 10, 2, 60, 52, 44, 36, 28, 20, 12, 4,
    62, 54, 46, 38, 30, 22, 14, 6, 64, 56, 48, 40, 32, 24, 16, 8,
    57, 49, 41, 33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3,
    61, 53, 45, 37, 29, 21, 13, 5, 63, 55, 47, 39, 31, 23, 15, 7,
];

const FP: [u8; 64] = [
    40, 8, 48, 16, 56, 24, 64, 32, 39, 7, 47, 15, 55, 23, 63, 31,
    38, 6, 46, 14, 54, 22, 62, 30, 37, 5, 45, 13, 53, 21, 61, 29,
    36, 4, 44, 12, 52, 20, 60, 28, 35, 3, 43, 11, 51, 19, 59, 27,
    34, 2, 42, 10, 50, 18, 58, 26, 33, 1, 41, 9, 49, 17, 57, 25,
];

const E: [u8; 48] = [
    32, 1, 2, 3, 4, 5, 4, 5, 6, 7, 8, 9, 8, 9, 10, 11,
    12, 13, 12, 13, 14, 15, 16, 17, 16, 17, 18, 19, 20, 21, 20, 21,
    22, 23, 24, 25, 24, 25, 26, 27, 28, 29, 28, 29, 30, 31, 32, 1,
];

const P: [u8; 32] = [
    16, 7, 20, 21, 29, 12, 28, 17, 1, 15, 23, 26, 5, 18, 31, 10,
    2, 8, 24, 14, 32, 27, 3, 9, 19, 13, 30, 6, 22, 11, 4, 25,
];

const PC1: [u8; 56] = [
    57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18,
    10, 2, 59, 51, 43, 35, 27, 19, 11, 3, 60, 52, 44, 36,
    63, 55, 47, 39, 31, 23, 15, 7, 62, 54, 46, 38, 30, 22,
    14, 6, 61, 53, 45, 37, 29, 21, 13, 5, 28, 20, 12, 4,
];

/// 0-based 压缩置换表；后半段在腾讯定制 DES 中按 `jc - 27`（而非标准 `jc - 28`）索引 `d`。
const PC2_ZERO: [u8; 48] = [
    13, 16, 10, 23, 0, 4, 2, 27, 14, 5, 20, 9, 22, 18, 11, 3,
    25, 7, 15, 6, 26, 19, 12, 1, 40, 51, 30, 36, 46, 54, 29, 39,
    50, 44, 32, 47, 43, 48, 38, 55, 33, 52, 45, 41, 49, 35, 28, 31,
];

const SHIFTS: [u32; 16] = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1];

/// 腾讯定制 S-Box：与标准 DES 有两处差异 `SBOX[1][1][7] = 15`（标准 14）、`SBOX[3][3][5] = 10`（标准 1）。
const SBOX: [[[u8; 16]; 4]; 8] = [
    [
        [14, 4, 13, 1, 2, 15, 11, 8, 3, 10, 6, 12, 5, 9, 0, 7],
        [0, 15, 7, 4, 14, 2, 13, 1, 10, 6, 12, 11, 9, 5, 3, 8],
        [4, 1, 14, 8, 13, 6, 2, 11, 15, 12, 9, 7, 3, 10, 5, 0],
        [15, 12, 8, 2, 4, 9, 1, 7, 5, 11, 3, 14, 10, 0, 6, 13],
    ],
    [
        [15, 1, 8, 14, 6, 11, 3, 4, 9, 7, 2, 13, 12, 0, 5, 10],
        [3, 13, 4, 7, 15, 2, 8, 15, 12, 0, 1, 10, 6, 9, 11, 5],
        [0, 14, 7, 11, 10, 4, 13, 1, 5, 8, 12, 6, 9, 3, 2, 15],
        [13, 8, 10, 1, 3, 15, 4, 2, 11, 6, 7, 12, 0, 5, 14, 9],
    ],
    [
        [10, 0, 9, 14, 6, 3, 15, 5, 1, 13, 12, 7, 11, 4, 2, 8],
        [13, 7, 0, 9, 3, 4, 6, 10, 2, 8, 5, 14, 12, 11, 15, 1],
        [13, 6, 4, 9, 8, 15, 3, 0, 11, 1, 2, 12, 5, 10, 14, 7],
        [1, 10, 13, 0, 6, 9, 8, 7, 4, 15, 14, 3, 11, 5, 2, 12],
    ],
    [
        [7, 13, 14, 3, 0, 6, 9, 10, 1, 2, 8, 5, 11, 12, 4, 15],
        [13, 8, 11, 5, 6, 15, 0, 3, 4, 7, 2, 12, 1, 10, 14, 9],
        [10, 6, 9, 0, 12, 11, 7, 13, 15, 1, 3, 14, 5, 2, 8, 4],
        [3, 15, 0, 6, 10, 10, 13, 8, 9, 4, 5, 11, 12, 7, 2, 14],
    ],
    [
        [2, 12, 4, 1, 7, 10, 11, 6, 8, 5, 3, 15, 13, 0, 14, 9],
        [14, 11, 2, 12, 4, 7, 13, 1, 5, 0, 15, 10, 3, 9, 8, 6],
        [4, 2, 1, 11, 10, 13, 7, 8, 15, 9, 12, 5, 6, 3, 0, 14],
        [11, 8, 12, 7, 1, 14, 2, 13, 6, 15, 0, 9, 10, 4, 5, 3],
    ],
    [
        [12, 1, 10, 15, 9, 2, 6, 8, 0, 13, 3, 4, 14, 7, 5, 11],
        [10, 15, 4, 2, 7, 12, 9, 5, 6, 1, 13, 14, 0, 11, 3, 8],
        [9, 14, 15, 5, 2, 8, 12, 3, 7, 0, 4, 10, 1, 13, 11, 6],
        [4, 3, 2, 12, 9, 5, 15, 10, 11, 14, 1, 7, 6, 0, 8, 13],
    ],
    [
        [4, 11, 2, 14, 15, 0, 8, 13, 3, 12, 9, 7, 5, 10, 6, 1],
        [13, 0, 11, 7, 4, 9, 1, 10, 14, 3, 5, 12, 2, 15, 8, 6],
        [1, 4, 11, 13, 12, 3, 7, 14, 10, 15, 6, 8, 0, 5, 9, 2],
        [6, 11, 13, 8, 1, 4, 10, 7, 9, 5, 0, 15, 14, 2, 3, 12],
    ],
    [
        [13, 2, 8, 4, 6, 15, 11, 1, 10, 9, 3, 14, 5, 0, 12, 7],
        [1, 15, 13, 8, 10, 3, 7, 4, 12, 5, 6, 11, 0, 14, 9, 2],
        [7, 11, 4, 1, 9, 12, 14, 2, 0, 6, 10, 13, 15, 3, 5, 8],
        [2, 1, 14, 7, 4, 10, 8, 13, 15, 12, 9, 0, 3, 5, 6, 11],
    ],
];

/// 按两个 little-endian `u32` 词序翻转 8 字节块，匹配腾讯定制 DES 的字内字节序。
fn swap_u32_pair(b: [u8; 8]) -> u64 {
    let hi = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let lo = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    ((hi as u64) << 32) | (lo as u64)
}

fn unswap_u32_pair(v: u64) -> [u8; 8] {
    let hi = (v >> 32) as u32;
    let lo = v as u32;
    let a = hi.to_le_bytes();
    let b = lo.to_le_bytes();
    [a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]]
}

fn perm(val: u64, table: &[u8], nbits: u32) -> u64 {
    let mut out = 0u64;
    for &p in table {
        out = (out << 1) | ((val >> (nbits - p as u32)) & 1);
    }
    out
}

fn subkeys(key8: [u8; 8]) -> [u64; 16] {
    let k = swap_u32_pair(key8);
    let k56 = perm(k, &PC1, 64);
    let mut c = ((k56 >> 28) & 0x0FFF_FFFF) as u32;
    let mut d = (k56 & 0x0FFF_FFFF) as u32;
    let mut ks = [0u64; 16];
    for i in 0..16 {
        let s = SHIFTS[i];
        c = ((c << s) | (c >> (28 - s))) & 0x0FFF_FFFF;
        d = ((d << s) | (d >> (28 - s))) & 0x0FFF_FFFF;
        let c32 = c << 4;
        let d32 = d << 4;
        let mut k48 = 0u64;
        for &jc in &PC2_ZERO[..24] {
            k48 = (k48 << 1) | ((c32 >> (31 - jc as u32)) & 1) as u64;
        }
        for &jc in &PC2_ZERO[24..] {
            // 腾讯定制 DES 偏移：后半段取 jc - 27。
            let bit = jc - 27;
            k48 = (k48 << 1) | ((d32 >> (31 - bit as u32)) & 1) as u64;
        }
        ks[i] = k48;
    }
    ks
}

fn reverse_keys(mut ks: [u64; 16]) -> [u64; 16] {
    ks.reverse();
    ks
}

fn des_block(block: [u8; 8], ks: &[u64; 16]) -> [u8; 8] {
    let b = perm(swap_u32_pair(block), &IP, 64);
    let mut l = (b >> 32) as u32;
    let mut r = b as u32;
    for &k in ks {
        let x = perm(r as u64, &E, 32) ^ k;
        let mut s_out = 0u32;
        for i in 0..8 {
            let chunk = ((x >> (42 - 6 * i)) & 0x3F) as usize;
            let row = ((chunk >> 4) & 2) | (chunk & 1);
            let col = (chunk >> 1) & 0xF;
            s_out = (s_out << 4) | SBOX[i][row][col] as u32;
        }
        let next_r = l ^ perm(s_out as u64, &P, 32) as u32;
        l = r;
        r = next_r;
    }
    unswap_u32_pair(perm(((r as u64) << 32) | l as u64, &FP, 64))
}

fn decrypt_schedule() -> [[u64; 16]; 3] {
    let k1: [u8; 8] = QRC_KEY[0..8].try_into().unwrap();
    let k2: [u8; 8] = QRC_KEY[8..16].try_into().unwrap();
    let k3: [u8; 8] = QRC_KEY[16..24].try_into().unwrap();
    [
        reverse_keys(subkeys(k3)),
        subkeys(k2),
        reverse_keys(subkeys(k1)),
    ]
}

fn qmc1_xor(buf: &mut [u8]) {
    for (i, byte) in buf.iter_mut().enumerate() {
        let idx = if i > 0x7FFF {
            (i % 0x7FFF) & 0x7F
        } else {
            i & 0x7F
        };
        *byte ^= PRIVKEY[idx];
    }
}

/// 解密本地 `QQMusicLyricNew` 中的加密 `.qrc` 文件（QMC1 + 定制 3DES-EDE + zlib）。
pub(crate) fn decode_local_qrc(bytes: &[u8]) -> Option<String> {
    if bytes.len() > LIMIT || bytes.len() < QRC_MAGIC_HEADER.len() + 8 {
        return None;
    }
    let mut buf = bytes.to_vec();
    qmc1_xor(&mut buf);
    if !buf.starts_with(QRC_MAGIC_HEADER) {
        return None;
    }
    let payload = &buf[QRC_MAGIC_HEADER.len()..];
    let block_len = payload.len() - (payload.len() % 8);
    if block_len == 0 {
        return None;
    }
    let schedule = decrypt_schedule();
    let mut decrypted = Vec::with_capacity(block_len);
    for chunk in payload[..block_len].chunks_exact(8) {
        let mut b: [u8; 8] = chunk.try_into().ok()?;
        for ks in &schedule {
            b = des_block(b, ks);
        }
        decrypted.extend_from_slice(&b);
    }
    let mut raw = String::new();
    flate2::read::ZlibDecoder::new(decrypted.as_slice())
        .take(LIMIT as u64 + 1)
        .read_to_string(&mut raw)
        .ok()?;
    (raw.len() <= LIMIT).then_some(raw)
}

#[cfg(windows)]
fn registry_cache_dir() -> Option<PathBuf> {
    use windows::{
        Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW,
        },
        core::w,
    };
    let mut size = 0u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Tencent\\QQMusic\\LogConfig"),
            w!("CACHEPATH"),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if status.0 != 0 || size == 0 || size > 4096 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Tencent\\QQMusic\\LogConfig"),
            w!("CACHEPATH"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status.0 != 0 {
        return None;
    }
    let _ = HKEY::default();
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let text = String::from_utf16_lossy(&buf[..len]);
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed).join("QQMusicLyricNew"))
}

#[cfg(not(windows))]
fn registry_cache_dir() -> Option<PathBuf> {
    None
}

fn webkit_ini_cache_dir(ini_path: &Path) -> Option<PathBuf> {
    let mut raw = String::new();
    fs::File::open(ini_path)
        .ok()?
        .take(65537)
        .read_to_string(&mut raw)
        .ok()?;
    let path_str = raw.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim().eq_ignore_ascii_case("Path") && !value.trim().is_empty())
            .then(|| value.trim())
    })?;
    let path = PathBuf::from(path_str);
    let cache_root = if path
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("WebkitCache"))
    {
        path.parent()?.to_path_buf()
    } else {
        path
    };
    Some(cache_root.join("QQMusicLyricNew"))
}

/// 定位 QQ 音乐本机 `QQMusicLyricNew` 歌词缓存目录。
pub fn lyric_dir() -> Option<PathBuf> {
    if let Some(dir) = registry_cache_dir()
        && dir.is_dir()
    {
        return Some(dir);
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let appdata = PathBuf::from(appdata);
        if let Some(dir) = webkit_ini_cache_dir(&appdata.join("Tencent/QQMusic/WebkitCachePath.ini"))
            && dir.is_dir()
        {
            return Some(dir);
        }
        let fallback = appdata.join("Tencent/QQMusic/QQMusicCache/QQMusicLyricNew");
        if fallback.is_dir() {
            return Some(fallback);
        }
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let fallback = PathBuf::from(profile).join("Documents/QQMusicCache/QQMusicLyricNew");
        if fallback.is_dir() {
            return Some(fallback);
        }
    }
    None
}

/// 解析 `{singer} - {name} - {secs} - {album}`（已去除 `_qm.qrc` 后缀）。
fn parse_stem(stem: &str) -> Option<(&str, String, Option<u32>)> {
    let parts: Vec<&str> = stem.split(" - ").collect();
    if parts.len() < 2 {
        return None;
    }
    let singer = parts[0].trim();
    if singer.is_empty() {
        return None;
    }
    if parts.len() >= 3
        && let Some(dur_idx) = parts[2..]
            .iter()
            .rposition(|p| !p.trim().is_empty() && p.trim().bytes().all(|b| b.is_ascii_digit()))
            .map(|rel| rel + 2)
    {
        let secs = parts[dur_idx].trim().parse::<u32>().ok();
        let name = parts[1..dur_idx].join(" - ").trim().to_owned();
        if !name.is_empty() {
            return Some((singer, name, secs));
        }
    }
    let name = parts[1..].join(" - ").trim().to_owned();
    (!name.is_empty()).then_some((singer, name, None))
}

/// QQ 音乐会把文件名中的 `.`、`/` 等非法字符替换为 `_`；归一化后再做歌名与歌手对比。
fn filename_identity_key(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn names_match(title: &str, artist: &str, file_name: &str, file_singer: &str) -> bool {
    let expected = song_identity(title, artist);
    let cand = song_identity(&file_name.replace('_', " "), &file_singer.replace('_', " "));
    if expected.0 == cand.0 && expected.1 == cand.1 {
        return true;
    }
    let norm_expected_title = filename_identity_key(&expected.0);
    let norm_cand_title = filename_identity_key(&cand.0);
    if norm_expected_title.is_empty() || norm_expected_title != norm_cand_title {
        return false;
    }
    let norm_expected_artist = filename_identity_key(artist);
    let norm_cand_artist = filename_identity_key(file_singer);
    if !norm_expected_artist.is_empty() && norm_expected_artist == norm_cand_artist {
        return true;
    }
    // 兼容多歌手分隔或 `G.E.M.邓紫棋` -> `G_E_M_邓紫棋` 的子串/首歌手匹配
    if !expected.1.is_empty() {
        let lead = filename_identity_key(&expected.1[0]);
        if !lead.is_empty() && (norm_cand_artist == lead || norm_cand_artist.starts_with(&lead)) {
            return true;
        }
    }
    false
}

fn read_file_bytes(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= LIMIT).then_some(bytes)
}

fn merge_qmts_translation(qrc_path: &Path, lyrics: &mut Lyrics) {
    let Some(name) = qrc_path.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    let Some(prefix) = name.strip_suffix("_qm.qrc") else {
        return;
    };
    let ts_path = qrc_path.with_file_name(format!("{prefix}_qmts.qrc"));
    let Some(bytes) = read_file_bytes(&ts_path) else {
        return;
    };
    let Some(raw) = decode_local_qrc(&bytes) else {
        return;
    };
    let mut trans = parse_lrc(&raw);
    trans.lines.retain(|line| {
        let text = line.text.trim();
        !text.is_empty() && text != "//" && !text.contains("著作权")
    });
    merge_translations(lyrics, &trans);
}

fn read_directory(root: &Path, title: &str, artist: &str, duration: f64) -> Option<Lyrics> {
    if title.trim().is_empty() || artist.trim().is_empty() {
        return None;
    }
    let tolerance = (duration * 0.03).max(10.0);
    let mut candidates = Vec::new();
    for entry in fs::read_dir(root).ok()?.filter_map(Result::ok) {
        let path = entry.path();
        let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(stem) = fname.strip_suffix("_qm.qrc") else {
            continue;
        };
        let Some((singer, name, file_dur)) = parse_stem(stem) else {
            continue;
        };
        if !names_match(title, artist, &name, singer) {
            continue;
        }
        if duration > 0.0
            && let Some(secs) = file_dur.filter(|&d| d > 0)
            && (secs as f64 - duration).abs() > tolerance
        {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() || meta.len() > LIMIT as u64 {
            continue;
        }
        let mtime = meta.modified().ok();
        let dur_diff = if duration > 0.0 {
            file_dur
                .filter(|&d| d > 0)
                .map_or(f64::MAX, |d| (d as f64 - duration).abs())
        } else {
            0.0
        };
        let is_short = duration <= 0.0
            && file_dur.is_some_and(|d| d > 0 && d < MIN_FULL_DURATION_SECS);
        candidates.push((is_short, dur_diff, mtime, path));
    }
    if duration > 0.0 {
        candidates.sort_by(|a, b| a.1.total_cmp(&b.1).then(Reverse(a.2).cmp(&Reverse(b.2))));
    } else {
        candidates.sort_by(|a, b| a.0.cmp(&b.0).then(Reverse(a.2).cmp(&Reverse(b.2))));
    }
    let mut transliterated = None;
    for (_, _, _, path) in candidates {
        let Some(bytes) = read_file_bytes(&path) else {
            continue;
        };
        let Some(raw) = decode_local_qrc(&bytes) else {
            continue;
        };
        let mut lyrics = lyrics_from_text(&raw);
        if !lyrics.synced {
            continue;
        }
        merge_qmts_translation(&path, &mut lyrics);
        if romanized(title, &lyrics) {
            if transliterated.is_none() {
                transliterated = Some(lyrics);
            }
            continue;
        }
        return Some(lyrics);
    }
    transliterated
}

pub fn read(title: &str, artist: &str, duration: f64) -> Option<Lyrics> {
    if title.trim().is_empty() || artist.trim().is_empty() {
        return None;
    }
    let dir = lyric_dir()?;
    read_directory(&dir, title, artist, duration)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn encrypt_schedule() -> [[u64; 16]; 3] {
        let k1: [u8; 8] = QRC_KEY[0..8].try_into().unwrap();
        let k2: [u8; 8] = QRC_KEY[8..16].try_into().unwrap();
        let k3: [u8; 8] = QRC_KEY[16..24].try_into().unwrap();
        [subkeys(k1), reverse_keys(subkeys(k2)), subkeys(k3)]
    }

    fn encode_local_qrc(plain: &str) -> Vec<u8> {
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(plain.as_bytes()).unwrap();
        let mut compressed = encoder.finish().unwrap();
        while !compressed.len().is_multiple_of(8) {
            compressed.push(0);
        }
        let schedule = encrypt_schedule();
        let mut buf = QRC_MAGIC_HEADER.to_vec();
        for chunk in compressed.chunks_exact(8) {
            let mut b: [u8; 8] = chunk.try_into().unwrap();
            for ks in &schedule {
                b = des_block(b, ks);
            }
            buf.extend_from_slice(&b);
        }
        qmc1_xor(&mut buf);
        buf
    }

    #[test]
    fn roundtrips_local_qrc_and_merges_qmts_translation() {
        let dir = std::env::temp_dir().join(format!("lumi-qq-qrc-test-{}", fastrand::u64(..)));
        fs::create_dir(&dir).unwrap();
        let qrc_xml = r#"<?xml version="1.0" encoding="utf-8"?><QrcInfos><LyricInfo LyricCount="1"><Lyric_1 LyricType="1" LyricContent="[1000,1000]Hel(1000,500)lo(1500,500)&#10;[3000,1000]Wor(3000,500)ld(3500,500)"/></LyricInfo></QrcInfos>"#;
        let qmts = "[00:00.00]QQ音乐享有本翻译作品的著作权\n[00:00.50]//\n[00:01.00]你好\n[00:03.00]世界\n";
        fs::write(
            dir.join("G_E_M_邓紫棋 - 测试歌曲 - 240 - 专辑_qm.qrc"),
            encode_local_qrc(qrc_xml),
        )
        .unwrap();
        fs::write(
            dir.join("G_E_M_邓紫棋 - 测试歌曲 - 240 - 专辑_qmts.qrc"),
            encode_local_qrc(qmts),
        )
        .unwrap();

        let lyrics = read_directory(&dir, "测试歌曲", "G.E.M.邓紫棋", 0.0).unwrap();
        assert_eq!(lyrics.format, crate::lyrics::LyricFormat::WordSynced);
        assert_eq!(lyrics.lines[0].text, "Hello");
        assert_eq!(lyrics.lines[0].translation.as_deref(), Some("你好"));
        assert_eq!(lyrics.lines[1].translation.as_deref(), Some("世界"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prefers_full_duration_over_short_snippet_when_duration_unknown() {
        let dir = std::env::temp_dir().join(format!("lumi-qq-dur-test-{}", fastrand::u64(..)));
        fs::create_dir(&dir).unwrap();
        let full = r#"<QrcInfos><Lyric_1 LyricContent="[1000,1000]完(1000,500)整(1500,500)"/></QrcInfos>"#;
        let snippet = r#"<QrcInfos><Lyric_1 LyricContent="[1000,1000]片(1000,500)段(1500,500)"/></QrcInfos>"#;
        fs::write(
            dir.join("孙燕姿 - 开始懂了 - 271 - 我要的幸福_qm.qrc"),
            encode_local_qrc(full),
        )
        .unwrap();
        fs::write(
            dir.join("孙燕姿 - 开始懂了 - 20 - _qm.qrc"),
            encode_local_qrc(snippet),
        )
        .unwrap();

        let lyrics = read_directory(&dir, "开始懂了", "孙燕姿", 0.0).unwrap();
        assert_eq!(lyrics.lines[0].text, "完整");

        let _ = fs::remove_dir_all(&dir);
    }
}
