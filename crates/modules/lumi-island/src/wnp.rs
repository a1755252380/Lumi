use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddrV4, TcpListener, TcpStream},
    str,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use lumi_core::event::{MediaProgress, MediaSessionInfo};

use crate::bridge::BridgeEvent;

const MAX_PAYLOAD: usize = 64 * 1024;
const MAX_HEADERS: usize = 8 * 1024;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);
const WRITE_TIMEOUT: Duration = Duration::from_millis(500);
const TEXT: u8 = 0x1;
const CLOSE: u8 = 0x8;
const PING: u8 = 0x9;
const PONG: u8 = 0xa;

pub struct WnpBridge {
    addr: SocketAddrV4,
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Shared {
    stopping: AtomicBool,
    client: Mutex<Option<Client>>,
}

struct Client {
    socket: TcpStream,
    outgoing: Option<SyncSender<Outgoing>>,
}

struct Outgoing {
    opcode: u8,
    payload: Vec<u8>,
}

impl WnpBridge {
    pub fn start(port: u16, publish: impl FnMut(BridgeEvent) + Send + 'static) -> io::Result<Self> {
        Self::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port), publish)
    }

    pub fn start_on_addr(
        addr: &str,
        publish: impl FnMut(BridgeEvent) + Send + 'static,
    ) -> io::Result<(Self, u16)> {
        let addr = addr.parse().map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "expected an IPv4 loopback address")
        })?;
        let bridge = Self::bind(addr, publish)?;
        let port = bridge.addr.port();
        Ok((bridge, port))
    }

    fn bind(
        addr: SocketAddrV4,
        publish: impl FnMut(BridgeEvent) + Send + 'static,
    ) -> io::Result<Self> {
        if *addr.ip() != Ipv4Addr::LOCALHOST {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "expected 127.0.0.1"));
        }
        let listener = TcpListener::bind(addr)?;
        let addr = SocketAddrV4::new(*addr.ip(), listener.local_addr()?.port());
        let shared = Arc::new(Shared::default());
        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("aether-wnp-listener".into())
            .spawn(move || serve(listener, &worker_shared, publish))?;
        Ok(Self { addr, shared, worker: Some(worker) })
    }

    pub fn toggle(&self) -> bool {
        self.send("PLAYPAUSE")
    }

    pub fn next(&self) -> bool {
        self.send("NEXT")
    }

    pub fn previous(&self) -> bool {
        self.send("PREVIOUS")
    }

    pub fn seek(&self, position_secs: f64, duration_secs: f64) -> bool {
        seek_command(position_secs, duration_secs).is_some_and(|command| self.send(&command))
    }

    fn send(&self, command: &str) -> bool {
        self.shared
            .client
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|client| client.outgoing.as_ref())
            .is_some_and(|writer| writer.try_send(Outgoing {
                opcode: TEXT,
                payload: command.as_bytes().to_vec(),
            }).is_ok())
    }
}

impl Drop for WnpBridge {
    fn drop(&mut self) {
        self.shared.stopping.store(true, Ordering::Release);
        if let Some(client) = self.shared.client.lock().unwrap().as_ref() {
            let _ = client.socket.shutdown(Shutdown::Both);
        }
        let _ = TcpStream::connect_timeout(&self.addr.into(), WRITE_TIMEOUT);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn serve(listener: TcpListener, shared: &Shared, mut publish: impl FnMut(BridgeEvent)) {
    while !shared.stopping.load(Ordering::Acquire) {
        let socket = match listener.accept() {
            Ok((socket, _)) => socket,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let Ok(shutdown_socket) = socket.try_clone() else { continue };
        {
            let mut client = shared.client.lock().unwrap();
            if shared.stopping.load(Ordering::Acquire) {
                break;
            }
            *client = Some(Client { socket: shutdown_socket, outgoing: None });
        }
        let upgraded = serve_client(socket, shared, &mut publish).unwrap_or(false);
        *shared.client.lock().unwrap() = None;
        if upgraded && !shared.stopping.load(Ordering::Acquire) {
            publish(BridgeEvent::MediaCleared);
        }
    }
}

fn serve_client(
    socket: TcpStream,
    shared: &Shared,
    publish: &mut impl FnMut(BridgeEvent),
) -> io::Result<bool> {
    socket.set_nodelay(true)?;
    socket.set_write_timeout(Some(WRITE_TIMEOUT))?;
    let mut reader = BufReader::new(socket);
    let Some(accept) = read_upgrade(&mut reader)? else {
        reader.get_mut().write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n")?;
        return Ok(false);
    };
    reader.get_ref().set_read_timeout(Some(Duration::from_millis(250)))?;
    let mut writer = reader.get_ref().try_clone()?;
    write!(writer, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n")?;

    // The reader and writer both block when idle. The control queue keeps the UI
    // independent of TCP backpressure and belongs to this connection only.
    let (send, receive) = mpsc::sync_channel::<Outgoing>(32);
    thread::scope(|scope| -> io::Result<()> {
        let worker = thread::Builder::new().name("aether-wnp-writer".into()).spawn_scoped(scope, move || {
            for frame in receive {
                if write_frame(&mut writer, frame.opcode, &frame.payload).is_err() || frame.opcode == CLOSE {
                    break;
                }
            }
            let _ = writer.shutdown(Shutdown::Both);
        })?;
        shared.client.lock().unwrap().as_mut().unwrap().outgoing = Some(send.clone());
        let close = read_messages(&mut reader, &shared.stopping, &send, publish);
        shared.client.lock().unwrap().as_mut().unwrap().outgoing = None;
        if let Some(payload) = close {
            let _ = send.try_send(Outgoing { opcode: CLOSE, payload });
        }
        drop(send);
        let _ = worker.join();
        Ok(())
    })?;
    Ok(true)
}

fn contains_token(header: &str, token: &str) -> bool {
    header.split(',').any(|value| value.trim().eq_ignore_ascii_case(token))
}

fn valid_origin(origin: &str) -> bool {
    origin.split_once("://").is_some_and(|(scheme, id)| {
        matches!(scheme, "chrome-extension" | "moz-extension" | "safari-web-extension")
            && !id.is_empty()
            && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

fn read_upgrade(reader: &mut BufReader<TcpStream>) -> io::Result<Option<String>> {
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let mut header = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        reader.get_ref().set_read_timeout(Some(remaining))?;
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            return Ok(None);
        }
        let mut consumed = 0;
        for &byte in chunk {
            header.push(byte);
            consumed += 1;
            if header.ends_with(b"\r\n\r\n") || header.len() == MAX_HEADERS {
                break;
            }
        }
        reader.consume(consumed);
        if header.ends_with(b"\r\n\r\n") {
            return Ok(str::from_utf8(&header).ok().and_then(upgrade_accept));
        }
        if header.len() == MAX_HEADERS {
            return Ok(None);
        }
    }
}

fn upgrade_accept(header: &str) -> Option<String> {
    let mut lines = header.strip_suffix("\r\n\r\n")?.split("\r\n");
    let mut request = lines.next()?.split_ascii_whitespace();
    if request.next()? != "GET"
        || !request.next()?.starts_with('/')
        || request.next()? != "HTTP/1.1"
        || request.next().is_some()
    {
        return None;
    }
    let (mut host, mut upgrade, mut connection, mut version) = (false, false, false, false);
    let mut key = None;
    for line in lines {
        let (name, value) = line.split_once(':')?;
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "host" => {
                let name = value.split(':').next()?;
                host = name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1";
            }
            "upgrade" => upgrade |= contains_token(value, "websocket"),
            "connection" => connection |= contains_token(value, "upgrade"),
            "sec-websocket-version" => version = value == "13",
            "sec-websocket-key" => {
                if key.replace(value).is_some() {
                    return None;
                }
            }
            "origin" if !valid_origin(value) => return None,
            _ => {}
        }
    }
    let key = key?;
    // Sixteen bytes encode as 22 base64 digits followed by two padding bytes.
    let nonce = key.strip_suffix("==")?;
    (host && upgrade && connection && version && nonce.len() == 22
        && nonce.bytes().all(|byte| BASE64.contains(&byte))
        && nonce.ends_with(['A', 'Q', 'g', 'w']))
        .then(|| websocket_accept(key))
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = chunk.get(1).copied().unwrap_or(0);
        let c = chunk.get(2).copied().unwrap_or(0);
        encoded.push(BASE64[usize::from(a >> 2)] as char);
        encoded.push(BASE64[usize::from(((a & 3) << 4) | (b >> 4))] as char);
        encoded.push(if chunk.len() > 1 { BASE64[usize::from(((b & 15) << 2) | (c >> 6))] as char } else { '=' });
        encoded.push(if chunk.len() > 2 { BASE64[usize::from(c & 63)] as char } else { '=' });
    }
    encoded
}

fn sha1(message: &[u8]) -> [u8; 20] {
    let mut hash = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    let padded_len = (message.len() + 9).next_multiple_of(64);
    let mut padded = Vec::with_capacity(padded_len);
    padded.extend_from_slice(message);
    padded.push(0x80);
    padded.resize(padded_len - 8, 0);
    padded.extend_from_slice(&(message.len() as u64 * 8).to_be_bytes());

    for block in padded.chunks_exact(64) {
        let mut words = [0u32; 80];
        for (word, bytes) in words.iter_mut().zip(block.chunks_exact(4)) {
            *word = u32::from_be_bytes(bytes.try_into().unwrap());
        }
        for round in 16..80 {
            words[round] = (words[round - 3] ^ words[round - 8] ^ words[round - 14] ^ words[round - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = hash;
        for (round, word) in words.into_iter().enumerate() {
            let (mix, constant) = match round {
                0..=19 => ((b & c) | (!b & d), 0x5a827999),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6),
            };
            let next = a.rotate_left(5).wrapping_add(mix).wrapping_add(e)
                .wrapping_add(constant).wrapping_add(word);
            [a, b, c, d, e] = [next, a, b.rotate_left(30), c, d];
        }
        for (word, sum) in hash.iter_mut().zip([a, b, c, d, e]) {
            *word = word.wrapping_add(sum);
        }
    }
    let mut digest = [0; 20];
    for (bytes, word) in digest.chunks_exact_mut(4).zip(hash) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    digest
}

fn websocket_accept(key: &str) -> String {
    const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
    base64(&sha1(format!("{key}{GUID}").as_bytes()))
}

struct Frame {
    fin: bool,
    opcode: u8,
    payload: Vec<u8>,
}

enum FrameError {
    Timeout,
    Io,
    Close(u16),
}

impl From<io::Error> for FrameError {
    fn from(_: io::Error) -> Self {
        Self::Io
    }
}

fn read_frame(reader: &mut impl Read) -> Result<Frame, FrameError> {
    let mut head = [0; 2];
    match reader.read_exact(&mut head) {
        Ok(()) => {}
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) =>
        {
            return Err(FrameError::Timeout);
        }
        Err(_) => return Err(FrameError::Io),
    }
    let fin = head[0] & 0x80 != 0;
    let opcode = head[0] & 0x0f;
    let len = head[1] & 0x7f;
    if head[0] & 0x70 != 0 || head[1] & 0x80 == 0
        || !matches!(opcode, 0 | TEXT | 2 | CLOSE | PING | PONG)
        || (opcode >= CLOSE && (!fin || len > 125))
    {
        return Err(FrameError::Close(1002));
    }
    let length = match len {
        126 => {
            let mut bytes = [0; 2];
            reader.read_exact(&mut bytes)?;
            let length = u64::from(u16::from_be_bytes(bytes));
            if length < 126 {
                return Err(FrameError::Close(1002));
            }
            length
        }
        127 => {
            let mut bytes = [0; 8];
            reader.read_exact(&mut bytes)?;
            let length = u64::from_be_bytes(bytes);
            if length < 65_536 || length >> 63 != 0 {
                return Err(FrameError::Close(1002));
            }
            length
        }
        len => u64::from(len),
    };
    if length > MAX_PAYLOAD as u64 {
        return Err(FrameError::Close(1009));
    }
    let mut mask = [0; 4];
    reader.read_exact(&mut mask)?;
    let mut payload = vec![0; length as usize];
    reader.read_exact(&mut payload)?;
    for (byte, key) in payload.iter_mut().zip(mask.into_iter().cycle()) {
        *byte ^= key;
    }
    Ok(Frame { fin, opcode, payload })
}

fn write_frame(writer: &mut impl Write, opcode: u8, payload: &[u8]) -> io::Result<()> {
    // All outbound messages are short control frames or commands.
    debug_assert!(payload.len() <= 125);
    let mut frame = [0; 127];
    frame[0] = 0x80 | opcode;
    frame[1] = payload.len() as u8;
    frame[2..2 + payload.len()].copy_from_slice(payload);
    writer.write_all(&frame[..2 + payload.len()])
}

fn close_reply(payload: Vec<u8>) -> Vec<u8> {
    match payload.as_slice() {
        [] => payload,
        [a, b, reason @ ..] => {
            let code = u16::from_be_bytes([*a, *b]);
            if !matches!(code, 1000..=1003 | 1007..=1014 | 3000..=4999) {
                1002u16.to_be_bytes().to_vec()
            } else if str::from_utf8(reason).is_err() {
                1007u16.to_be_bytes().to_vec()
            } else {
                payload
            }
        }
        _ => 1002u16.to_be_bytes().to_vec(),
    }
}

fn read_messages(
    reader: &mut impl Read,
    stopping: &AtomicBool,
    writer: &SyncSender<Outgoing>,
    publish: &mut impl FnMut(BridgeEvent),
) -> Option<Vec<u8>> {
    let mut media = WnpMedia::default();
    let mut fragmented: Option<Vec<u8>> = None;
    loop {
        if stopping.load(Ordering::Acquire) {
            return None;
        }
        let frame = match read_frame(reader) {
            Ok(frame) => frame,
            Err(FrameError::Timeout) => continue,
            Err(FrameError::Io) => return None,
            Err(FrameError::Close(code)) => return Some(code.to_be_bytes().to_vec()),
        };
        let message = match frame.opcode {
            PING => {
                writer.try_send(Outgoing { opcode: PONG, payload: frame.payload }).ok()?;
                continue;
            }
            PONG => continue,
            CLOSE => return Some(close_reply(frame.payload)),
            TEXT if fragmented.is_none() && frame.fin => frame.payload,
            TEXT if fragmented.is_none() => {
                fragmented = Some(frame.payload);
                continue;
            }
            0 if fragmented.is_some() => {
                let partial = fragmented.as_mut().unwrap();
                if partial.len() + frame.payload.len() > MAX_PAYLOAD {
                    return Some(1009u16.to_be_bytes().to_vec());
                }
                partial.extend_from_slice(&frame.payload);
                if !frame.fin {
                    continue;
                }
                fragmented.take().unwrap()
            }
            2 if fragmented.is_none() => return Some(1003u16.to_be_bytes().to_vec()),
            _ => return Some(1002u16.to_be_bytes().to_vec()),
        };
        let Ok(text) = str::from_utf8(&message) else {
            return Some(1007u16.to_be_bytes().to_vec());
        };
        if let Some(event) = media.update(text, Instant::now()) {
            publish(event);
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Playback {
    #[default]
    Stopped,
    Playing,
    Paused,
}

#[derive(Default)]
struct WnpMedia {
    player: String,
    title: String,
    artist: String,
    album: String,
    playback: Playback,
    position: Option<(f64, Instant)>,
    duration: Option<f64>,
}

impl WnpMedia {
    fn update(&mut self, message: &str, now: Instant) -> Option<BridgeEvent> {
        let (key, value) = message.split_once(':')?;
        let value = value.trim();
        match key {
            "PLAYER" => set_text(&mut self.player, value)?,
            "TITLE" => {
                if !self.title.is_empty() && self.title != value {
                    self.position = Some((0.0, now));
                }
                set_text(&mut self.title, value)?;
            }
            "ARTIST" => set_text(&mut self.artist, value)?,
            "ALBUM" => set_text(&mut self.album, value)?,
            "DURATION" => self.duration = Some(parse_time(value)?),
            "POSITION" => self.position = Some((parse_time(value)?, now)),
            "STATE" => {
                let playback = match value {
                    "0" => Playback::Stopped,
                    "1" => Playback::Playing,
                    "2" => Playback::Paused,
                    _ => return None,
                };
                if playback == Playback::Stopped {
                    self.playback = playback;
                    self.position = None;
                    return Some(BridgeEvent::MediaCleared);
                }
                if playback == self.playback {
                    return None;
                }
                if self.playback != Playback::Stopped {
                    self.position = self.position.map(|(seconds, sampled)| {
                        let elapsed = if self.playback == Playback::Playing {
                            now.saturating_duration_since(sampled).as_secs_f64()
                        } else {
                            0.0
                        };
                        (seconds + elapsed, now)
                    });
                } else if let Some((seconds, _)) = self.position {
                    self.position = Some((seconds, now));
                }
                self.playback = playback;
            }
            _ => return None,
        }
        if self.title.is_empty() {
            return (key == "TITLE").then_some(BridgeEvent::MediaCleared);
        }
        if self.playback == Playback::Stopped {
            return None;
        }
        let progress = self.duration.filter(|&duration| duration > 0.0).map(|duration| {
            let (position, sampled_at) = self.position.unwrap_or((0.0, now));
            MediaProgress { position_seconds: position.min(duration), duration_seconds: duration, sampled_at }
        });
        let info = MediaSessionInfo {
            is_video: false,
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            source_app: if self.player.is_empty() { "WebNowPlaying".into() } else { self.player.clone() },
            is_playing: self.playback == Playback::Playing,
            can_seek: true,
            lyric: None,
            accent_rgb: None,
            artwork: None,
            song_id: None,
            volume: None,
        };
        Some(BridgeEvent::MediaUpdated(info, progress, None))
    }
}

fn set_text(field: &mut String, value: &str) -> Option<()> {
    if field == value {
        return None;
    }
    field.clear();
    field.push_str(value);
    Some(())
}

fn parse_time(text: &str) -> Option<f64> {
    let mut parts = text.rsplit(':');
    let seconds = parts.next()?.parse::<f64>().ok()?;
    let Some(minutes) = parts.next() else {
        return Duration::try_from_secs_f64(seconds).ok().map(|_| seconds);
    };
    let minutes = minutes.parse::<u64>().ok()?;
    let hours = parts.next().map_or(Some(0), |part| {
        (minutes < 60).then(|| part.parse::<u64>().ok()).flatten()
    })?;
    if parts.next().is_some() || !(0.0..60.0).contains(&seconds) {
        return None;
    }
    let total = hours as f64 * 3600.0 + minutes as f64 * 60.0 + seconds;
    Duration::try_from_secs_f64(total).ok().map(|_| total)
}

fn seek_command(position: f64, duration: f64) -> Option<String> {
    if !position.is_finite() || Duration::try_from_secs_f64(duration).is_err() || duration <= 0.0 {
        return None;
    }
    let seconds = position.clamp(0.0, duration);
    // Match legacy adapters: integer seconds followed by the fractional track position.
    Some(format!("SETPOSITION {:.0}:{:.6}", seconds.trunc(), seconds / duration))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";
    const ACCEPT: &str = "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";
    const TIMEOUT: Duration = Duration::from_secs(5);

    #[test]
    fn websocket_accept_matches_rfc_6455_section_1_3() {
        assert_eq!(websocket_accept(KEY), ACCEPT);
        let headers = upgrade_headers("chrome-extension://abcdefghijklmnop");
        assert_eq!(upgrade_accept(&headers).as_deref(), Some(ACCEPT));
        assert!(upgrade_accept(&upgrade_headers("https://unrelated.example")).is_none());
        assert!(upgrade_accept(&headers.replace(KEY, "invalid")).is_none());
    }

    #[test]
    fn parses_times_and_tracks_play_pause_and_stop() {
        for (text, seconds) in [("04:03", 243.0), ("1:02:03.5", 3723.5), ("92.5", 92.5)] {
            assert_eq!(parse_time(text), Some(seconds));
        }
        for invalid in ["", "1:75", "1:77:00", "1:2:3:4", "-1", "NaN", "inf"] {
            assert_eq!(parse_time(invalid), None, "{invalid}");
        }

        let now = Instant::now();
        let mut media = WnpMedia::default();
        for message in ["PLAYER:Browser", "TITLE:A title: with a colon", "DURATION:04:03", "POSITION:1:32"] {
            assert!(media.update(message, now).is_none());
        }
        let Some(BridgeEvent::MediaUpdated(info, Some(progress), None)) =
            media.update("STATE:1", now)
        else {
            panic!("expected a playing track with progress");
        };
        assert!(info.is_playing && info.can_seek);
        assert_eq!(info.source_app, "Browser");
        assert_eq!(info.title, "A title: with a colon");
        assert_eq!(progress.position_seconds, 92.0);
        assert_eq!(progress.duration_seconds, 243.0);

        let Some(BridgeEvent::MediaUpdated(info, Some(progress), None)) =
            media.update("STATE:2", now + Duration::from_secs(2))
        else {
            panic!("expected a paused track");
        };
        assert!(!info.is_playing);
        assert_eq!(progress.position_seconds, 94.0);
        assert!(matches!(media.update("STATE:0", now), Some(BridgeEvent::MediaCleared)));
        assert!(media.update("STATE:3", now).is_none());
    }

    #[test]
    fn formats_legacy_setposition_commands() {
        assert_eq!(seek_command(92.0, 243.0).as_deref(), Some("SETPOSITION 92:0.378601"));
        assert_eq!(seek_command(-2.0, 90.0).as_deref(), Some("SETPOSITION 0:0.000000"));
        assert_eq!(seek_command(91.0, 90.0).as_deref(), Some("SETPOSITION 90:1.000000"));
        assert!(seek_command(0.0, 0.0).is_none());
        assert!(seek_command(f64::NAN, 90.0).is_none());
    }

    fn upgrade_headers(origin: &str) -> String {
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: keep-alive, Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {KEY}\r\nOrigin: {origin}\r\n\r\n")
    }

    fn connect(port: u16) -> BufReader<TcpStream> {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream.set_read_timeout(Some(TIMEOUT)).unwrap();
        stream.set_write_timeout(Some(TIMEOUT)).unwrap();
        BufReader::new(stream)
    }

    fn masked_frame(writer: &mut impl Write, first: u8, data: &[u8]) {
        let mask = [53, 66, 0x95, 0x16];
        writer.write_all(&[first, 0x80 | data.len() as u8]).unwrap();
        writer.write_all(&mask).unwrap();
        let body: Vec<_> = data.iter().zip(mask.into_iter().cycle()).map(|(byte, key)| byte ^ key).collect();
        writer.write_all(&body).unwrap();
    }

    fn server_frame(reader: &mut impl Read, opcode: u8) -> Vec<u8> {
        let mut header = [0; 2];
        reader.read_exact(&mut header).unwrap();
        assert_eq!(header[0], 0x80 | opcode);
        assert!(header[1] <= 125, "expected short unmasked server frame");
        let mut data = vec![0; usize::from(header[1])];
        reader.read_exact(&mut data).unwrap();
        data
    }

    fn read_upgrade_response(client: &mut impl BufRead) {
        let mut response = String::new();
        while !response.ends_with("\r\n\r\n") {
            assert_ne!(client.read_line(&mut response).unwrap(), 0);
        }
        assert!(response.starts_with("HTTP/1.1 101 "));
        assert!(response.contains(&format!("Sec-WebSocket-Accept: {ACCEPT}\r\n")));
    }

    fn drop_with_timeout(bridge: WnpBridge) {
        let (send, receive) = mpsc::channel();
        let worker = thread::spawn(move || {
            drop(bridge);
            send.send(()).unwrap();
        });
        receive.recv_timeout(TIMEOUT).expect("WebNowPlaying shutdown timed out");
        worker.join().unwrap();
    }

    #[test]
    fn loopback_duplex_handles_frames_and_releases_the_track() {
        let (send, events) = mpsc::channel();
        let (bridge, port) = WnpBridge::start_on_addr("127.0.0.1:0", move |event| {
            let _ = send.send(event);
        }).unwrap();
        assert!(!bridge.toggle());
        assert!(WnpBridge::start(port, |_| {}).is_err());
        let mut client = connect(port);
        client.get_mut().write_all(upgrade_headers("moz-extension://abc123").as_bytes()).unwrap();
        // Send a fragmented message and a ping before reading the upgrade response.
        masked_frame(client.get_mut(), TEXT, b"TITLE:Loop");
        masked_frame(client.get_mut(), 0x80 | PING, b"keepalive");
        masked_frame(client.get_mut(), 0x80, b"back");
        for msg in [b"DURATION:04:03".as_slice(), b"POSITION:01:32", b"STATE:1"] {
            masked_frame(client.get_mut(), 0x80 | TEXT, msg);
        }
        read_upgrade_response(&mut client);
        assert_eq!(server_frame(&mut client, PONG), b"keepalive");
        assert!(matches!(
            events.recv_timeout(TIMEOUT).unwrap(),
            BridgeEvent::MediaUpdated(info, Some(MediaProgress {
                position_seconds: 92.0, duration_seconds: 243.0, ..
            }), None) if info.title == "Loopback" && info.is_playing
        ));
        assert!(bridge.seek(92.0, 243.0));
        assert!(bridge.toggle());
        assert!(bridge.next());
        assert!(bridge.previous());
        for command in ["SETPOSITION 92:0.378601", "PLAYPAUSE", "NEXT", "PREVIOUS"] {
            assert_eq!(server_frame(&mut client, TEXT), command.as_bytes());
        }
        drop(client);
        assert!(matches!(events.recv_timeout(TIMEOUT).unwrap(), BridgeEvent::MediaCleared));
        assert!(!bridge.toggle());

        let mut client = connect(port);
        client.get_mut().write_all(upgrade_headers("chrome-extension://abc123").as_bytes()).unwrap();
        read_upgrade_response(&mut client);
        masked_frame(client.get_mut(), 0x80 | CLOSE, &1000u16.to_be_bytes());
        assert_eq!(server_frame(&mut client, CLOSE), 1000u16.to_be_bytes());
        assert!(matches!(events.recv_timeout(TIMEOUT).unwrap(), BridgeEvent::MediaCleared));
        drop_with_timeout(bridge);
    }

    #[test]
    fn drop_interrupts_a_blocked_websocket_reader() {
        let (bridge, port) = WnpBridge::start_on_addr("127.0.0.1:0", |_| {}).unwrap();
        let mut client = connect(port);
        client.get_mut().write_all(upgrade_headers("chrome-extension://abc123").as_bytes()).unwrap();
        read_upgrade_response(&mut client);
        drop_with_timeout(bridge);
    }

    #[test]
    fn rejects_invalid_frames_before_reading_the_payload() {
        assert!(matches!(read_frame(&mut [0x81, 0].as_slice()), Err(FrameError::Close(1002))));
        let oversized = [0x81, 0xff, 0, 0, 0, 0, 0, 1, 0, 1];
        assert!(matches!(read_frame(&mut oversized.as_slice()), Err(FrameError::Close(1009))));
        let fragmented_ping = [PING, 0x80];
        assert!(matches!(read_frame(&mut fragmented_ping.as_slice()), Err(FrameError::Close(1002))));
    }
}
