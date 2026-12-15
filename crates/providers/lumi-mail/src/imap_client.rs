use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use lumi_core::{config::MailAccount, secrets};
use schannel::{
    schannel_cred::{Direction, SchannelCred},
    tls_stream::{Builder, TlsStream},
};

use crate::proxy;

const TIMEOUT: Duration = Duration::from_secs(12);
pub(crate) const MAX_MESSAGE: usize = 262_144;
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_RESPONSE_LINES: usize = 4096;

pub fn server(account: &MailAccount) -> (&str, u16) {
    match account.host.as_str() {
        "qq" => ("imap.qq.com", 993),
        "163" => ("imap.163.com", 993),
        "126" => ("imap.126.com", 993),
        "exmail" => ("imap.exmail.qq.com", 993),
        "gmail" => ("imap.gmail.com", 993),
        "icloud" => ("imap.mail.me.com", 993),
        host => (host, if account.port == 0 { 993 } else { account.port }),
    }
}

fn needs_netease_id(host: &str) -> bool {
    host.eq_ignore_ascii_case("imap.163.com")
        || host.eq_ignore_ascii_case("imap.126.com")
        || host.eq_ignore_ascii_case("imap.yeah.net")
}

#[derive(Debug, Clone)]
pub(crate) struct FetchedHeader {
    pub uid: u32,
    pub seen: bool,
    pub internal_date: Option<String>,
    pub header_bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdleOutcome {
    /// 服务器推送了新邮件或邮箱状态变更（EXISTS/RECENT）。
    MailboxChanged,
    /// 到达保活续命窗口或收到停止信号。
    TimeoutOrStopped,
}

pub(crate) struct Client {
    reader: BufReader<TlsStream<TcpStream>>,
    tag: u32,
    pub uid_validity: u32,
    exists: u32,
    capabilities: Option<Vec<String>>,
}

impl Client {
    pub fn login(
        account: &MailAccount,
        stopped: &AtomicBool,
        active_socket: &Mutex<Option<TcpStream>>,
    ) -> io::Result<Self> {
        Self::open(account, stopped, active_socket, b"SELECT INBOX")
    }

    pub fn examine(account: &MailAccount) -> io::Result<Self> {
        Self::open(
            account,
            &AtomicBool::new(false),
            &Mutex::new(None),
            b"EXAMINE INBOX",
        )
    }

    pub fn select(account: &MailAccount) -> io::Result<Self> {
        Self::open(
            account,
            &AtomicBool::new(false),
            &Mutex::new(None),
            b"SELECT INBOX",
        )
    }

    fn open(
        account: &MailAccount,
        stopped: &AtomicBool,
        active_socket: &Mutex<Option<TcpStream>>,
        selection: &[u8],
    ) -> io::Result<Self> {
        let (host, port) = server(account);
        let mut password = secrets::read(&account.credential)
            .map_err(|_| io::Error::other("无法读取 Windows 邮箱凭据"))?
            .filter(|value| !value.is_empty())
            .ok_or_else(|| io::Error::other("未找到邮箱授权码凭据，请重新关联邮箱"))?;
        let mut credentials = Vec::with_capacity(account.username.len() + password.len() + 20);
        credentials.extend_from_slice(b"LOGIN ");
        let quoted = quote(&mut credentials, account.username.as_bytes()).and_then(|()| {
            credentials.push(b' ');
            quote(&mut credentials, &password)
        });
        password.fill(0);
        let login: io::Result<Self> = quoted.and_then(|()| {
            let mut client = Self::connect(host, port, account.use_proxy, stopped, active_socket)?;
            if needs_netease_id(host) {
                // RFC 2971 pre-login ID handshake required by 163/126 Mail.
                let _ = client.command(
                    br#"ID ("name" "Lumi" "version" "1.0.0" "vendor" "Lumi")"#,
                );
            }
            client.command(&credentials).map_err(|err| {
                let msg = err.to_string();
                if msg.contains("Unsafe Login") || msg.contains("kefu.163.com") {
                    io::Error::other("网易邮箱拒绝登录，请确认已开启 IMAP 并使用客户端授权码")
                } else {
                    io::Error::other("邮箱认证失败，请检查邮箱地址、IMAP 开关和客户端授权码")
                }
            })?;
            if needs_netease_id(host) {
                // Send ID once more post-login in case server expects it in authenticated state.
                let _ = client.command(
                    br#"ID ("name" "Lumi" "version" "1.0.0" "vendor" "Lumi")"#,
                );
            }
            Ok(client)
        });
        credentials.fill(0);
        let mut client = login?;
        let response = client.command(selection).map_err(|err| {
            let msg = err.to_string();
            if msg.contains("Unsafe Login") {
                io::Error::other("网易邮箱安全拦截（Unsafe Login），请确认已开启 IMAP 服务")
            } else {
                io::Error::other("无法打开收件箱（INBOX），请检查邮箱 IMAP 权限")
            }
        })?;
        client.exists = response
            .lines
            .iter()
            .find_map(|line| {
                std::str::from_utf8(line)
                    .ok()?
                    .strip_prefix("* ")?
                    .strip_suffix(" EXISTS")?
                    .parse()
                    .ok()
            })
            .unwrap_or_default();
        client.uid_validity = response
            .lines
            .iter()
            .find_map(|line| {
                let line = String::from_utf8_lossy(line);
                let value = line.split_once("[UIDVALIDITY ")?.1.split_once(']')?.0;
                value.parse::<u32>().ok()
            })
            .ok_or_else(|| io::Error::other("邮箱服务器未返回有效的 UIDVALIDITY"))?;
        Ok(client)
    }

    fn connect(
        host: &str,
        port: u16,
        use_proxy: bool,
        stopped: &AtomicBool,
        active_socket: &Mutex<Option<TcpStream>>,
    ) -> io::Result<Self> {
        let socket = if let Some(endpoint) = proxy::route(use_proxy) {
            proxy::connect_via_http_proxy(&endpoint, host, port, stopped)?
        } else if use_proxy && !lumi_core::proxy::follow_system() {
            // 单账户明确要求代理时，不因代理缺失而回退直连。
            return Err(io::Error::other("未检测到已启用的 Windows 手动 HTTP 代理"));
        } else {
            let mut connected = None;
            let addrs: Vec<_> = (host, port)
                .to_socket_addrs()
                .map_err(|_| io::Error::other(format!("无法解析邮件服务器域名 {host}")))?
                .take(4)
                .collect();
            for address in addrs {
                if stopped.load(Ordering::Acquire) {
                    return Err(io::Error::new(io::ErrorKind::Interrupted, "连接已取消"));
                }
                if let Ok(stream) = TcpStream::connect_timeout(&address, TIMEOUT) {
                    connected = Some(stream);
                    break;
                }
            }
            connected.ok_or_else(|| {
                io::Error::other(format!("无法连接到 {host}:{port}，请检查网络或代理设置"))
            })?
        };
        socket.set_read_timeout(Some(TIMEOUT))?;
        socket.set_write_timeout(Some(TIMEOUT))?;
        {
            let mut active = active_socket
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if stopped.load(Ordering::Acquire) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "连接已取消"));
            }
            *active = Some(socket.try_clone()?);
        }
        let credential = SchannelCred::builder().acquire(Direction::Outbound)?;
        let tls = Builder::new()
            .domain(host)
            .connect(credential, socket)
            .map_err(|_| io::Error::other(format!("与 {host} 建立 TLS 安全连接失败")))?;
        let mut client = Self {
            reader: BufReader::new(tls),
            tag: 0,
            uid_validity: 0,
            exists: 0,
            capabilities: None,
        };
        let greeting = client.line()?;
        if !greeting.starts_with(b"* OK") && !greeting.starts_with(b"* PREAUTH") {
            return Err(io::Error::other("邮件服务器返回了无效的初始握手响应"));
        }
        Ok(client)
    }

    pub fn noop(&mut self) -> io::Result<()> {
        let response = self.command(b"NOOP")?;
        for line in &response.lines {
            if let Ok(text) = std::str::from_utf8(line)
                && let Some(n) = text
                    .strip_prefix("* ")
                    .and_then(|s| s.strip_suffix(" EXISTS"))
                    .and_then(|s| s.parse::<u32>().ok())
            {
                self.exists = n;
            }
        }
        Ok(())
    }

    /// 优雅退出 IMAP 会话，避免服务器残留幽灵连接占用并发名额。
    pub fn logout(mut self) {
        let _ = self.reader.get_ref().get_ref().set_read_timeout(Some(Duration::from_secs(2)));
        let _ = self.reader.get_ref().get_ref().set_write_timeout(Some(Duration::from_secs(2)));
        let _ = self.command(b"LOGOUT");
    }

    /// 进入 RFC 2177 IMAP IDLE 长连接实时推送等待；收到新邮件或到达保活周期时自动发送 DONE 返回。
    pub fn idle(
        &mut self,
        max_wait: Duration,
        stopped: &AtomicBool,
    ) -> io::Result<IdleOutcome> {
        self.tag = self.tag.wrapping_add(1);
        let tag = format!("A{:08} ", self.tag);
        {
            let tls = self.reader.get_mut();
            tls.write_all(tag.as_bytes())?;
            tls.write_all(b"IDLE\r\n")?;
            tls.flush()?;
        }
        // 等待服务端返回 `+ idling` 续行确认
        let ack = self.line()?;
        if !ack.starts_with(b"+") {
            return Err(io::Error::other(format!(
                "服务器拒绝进入 IDLE 模式：{}",
                String::from_utf8_lossy(&ack)
            )));
        }

        // 缩短单次读超时以便快速响应退出信号，同时持续阻塞等待服务器推送
        let _ = self
            .reader
            .get_ref()
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(2)));

        let deadline = Instant::now() + max_wait;
        let mut changed = false;
        let mut read_err = None;
        while Instant::now() < deadline && !stopped.load(Ordering::Acquire) {
            match self.line() {
                Ok(line) => {
                    let upper = String::from_utf8_lossy(&line).to_ascii_uppercase();
                    if let Some(n) = upper
                        .strip_prefix("* ")
                        .and_then(|s| s.strip_suffix(" EXISTS"))
                        .and_then(|s| s.parse::<u32>().ok())
                    {
                        self.exists = n;
                        changed = true;
                        break;
                    }
                    if upper.starts_with("* ") && upper.ends_with(" RECENT") {
                        changed = true;
                        break;
                    }
                    if line.starts_with(tag.as_bytes()) {
                        // 服务器主动结束了 IDLE
                        let _ = self
                            .reader
                            .get_ref()
                            .get_ref()
                            .set_read_timeout(Some(TIMEOUT));
                        return Ok(IdleOutcome::TimeoutOrStopped);
                    }
                }
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                Err(err) => {
                    read_err = Some(err);
                    break;
                }
            }
        }

        let _ = self
            .reader
            .get_ref()
            .get_ref()
            .set_read_timeout(Some(TIMEOUT));
        if let Some(err) = read_err {
            return Err(err);
        }

        // 发送 DONE 退出 IDLE 状态并读完带 tag 的结束响应
        {
            let tls = self.reader.get_mut();
            tls.write_all(b"DONE\r\n")?;
            tls.flush()?;
        }
        let done_deadline = Instant::now() + TIMEOUT;
        for _ in 0..256 {
            if Instant::now() >= done_deadline {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "结束 IDLE 超时"));
            }
            let line = self.line()?;
            if let Some(status) = line.strip_prefix(tag.as_bytes()) {
                return if status == b"OK" || status.starts_with(b"OK ") {
                    Ok(if changed {
                        IdleOutcome::MailboxChanged
                    } else {
                        IdleOutcome::TimeoutOrStopped
                    })
                } else {
                    Err(io::Error::other(String::from_utf8_lossy(status).into_owned()))
                };
            }
            let upper = String::from_utf8_lossy(&line).to_ascii_uppercase();
            if upper.starts_with("* ") && (upper.ends_with(" EXISTS") || upper.ends_with(" RECENT")) {
                changed = true;
            }
        }
        Err(io::Error::other("结束 IDLE 时服务器响应异常"))
    }

    pub fn unseen(&mut self) -> io::Result<Vec<u32>> {
        let response = self.command(b"UID SEARCH UNSEEN")?;
        let mut ids: Vec<_> = response
            .lines
            .iter()
            .filter_map(|line| line.strip_prefix(b"* SEARCH"))
            .flat_map(|line| line.split(|byte| byte.is_ascii_whitespace()))
            .filter_map(|uid| std::str::from_utf8(uid).ok()?.parse::<u32>().ok())
            .filter(|uid| *uid > 0)
            .collect();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        ids.dedup();
        ids.truncate(32);
        Ok(ids)
    }

    pub fn fetch(&mut self, uid: u32) -> io::Result<Vec<u8>> {
        self.fetch_part(uid, "")
    }

    pub fn recent_uids(&mut self, limit: u32) -> io::Result<Vec<u32>> {
        if self.exists == 0 || limit == 0 {
            return Ok(Vec::new());
        }
        let start = self.exists.saturating_sub(limit - 1).max(1);
        let result = self.command(format!("UID SEARCH {start}:{}", self.exists).as_bytes())?;
        let mut ids: Vec<u32> = result
            .lines
            .iter()
            .filter_map(|line| std::str::from_utf8(line.strip_prefix(b"* SEARCH")?).ok())
            .flat_map(str::split_ascii_whitespace)
            .filter_map(|uid| uid.parse().ok())
            .filter(|uid| *uid > 0)
            .collect();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        ids.dedup();
        ids.truncate(limit as usize);
        Ok(ids)
    }

    #[allow(dead_code)]
    pub fn unread_count(&mut self) -> io::Result<u32> {
        let result = self.command(b"STATUS INBOX (UNSEEN)")?;
        result
            .lines
            .iter()
            .find_map(|line| {
                let text = std::str::from_utf8(line).ok()?.strip_prefix("* STATUS ")?;
                text.rsplit_once("(UNSEEN ")?
                    .1
                    .strip_suffix(')')?
                    .parse()
                    .ok()
            })
            .ok_or_else(|| io::Error::other("无法解析未读邮件数量"))
    }

    /// Batch-fetch UID, FLAGS, INTERNALDATE and selected headers in one IMAP round-trip.
    pub fn fetch_headers(&mut self, uids: &[u32]) -> io::Result<Vec<FetchedHeader>> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let set = uids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let cmd = format!(
            "UID FETCH {set} (UID FLAGS INTERNALDATE BODY.PEEK[HEADER.FIELDS (SUBJECT FROM DATE)])"
        );
        let response = self.command(cmd.as_bytes())?;
        let mut results = Vec::with_capacity(uids.len());

        // Walk lines and associate each `* <seq> FETCH ...` block with its literal payload.
        let mut idx = 0;
        while idx < response.lines.len() {
            let line_str = String::from_utf8_lossy(&response.lines[idx]);
            if line_str.starts_with("* ") && line_str.to_ascii_uppercase().contains(" FETCH ") {
                let mut block = line_str.into_owned();
                let mut header_bytes = response.literal_at(idx).cloned();
                let mut next = idx + 1;
                while next < response.lines.len() {
                    let peek = String::from_utf8_lossy(&response.lines[next]);
                    if peek.starts_with("* ") && peek.to_ascii_uppercase().contains(" FETCH ") {
                        break;
                    }
                    if header_bytes.is_none() {
                        header_bytes = response.literal_at(next).cloned();
                    }
                    block.push(' ');
                    block.push_str(&peek);
                    next += 1;
                }
                if let Some(uid) = parse_uid_field(&block) {
                    let seen = parse_seen_flag(&block);
                    let internal_date = parse_internal_date(&block);
                    results.push(FetchedHeader {
                        uid,
                        seen,
                        internal_date,
                        header_bytes: header_bytes.unwrap_or_default(),
                    });
                }
                idx = next;
            } else {
                idx += 1;
            }
        }
        Ok(results)
    }

    pub fn fetch_part(&mut self, uid: u32, part: &str) -> io::Result<Vec<u8>> {
        let command = format!("UID FETCH {uid} (UID BODY.PEEK[{part}]<0.{MAX_MESSAGE}>)");
        let response = self.command(command.as_bytes())?;
        let matched = response
            .lines
            .iter()
            .any(|line| parse_uid_field(&String::from_utf8_lossy(line)) == Some(uid));
        if !matched {
            return Err(io::Error::other("服务器未返回请求的邮件内容"));
        }
        response
            .literals
            .into_iter()
            .next()
            .map(|(_, bytes)| bytes)
            .ok_or_else(|| io::Error::other("邮件正文为空或读取失败"))
    }

    pub fn uid_exists(&mut self, uid: u32) -> io::Result<bool> {
        let response = self.command(format!("UID SEARCH UID {uid}").as_bytes())?;
        Ok(response.lines.iter().any(|line| {
            line.strip_prefix(b"* SEARCH").is_some_and(|rest| {
                rest.split(|b| b.is_ascii_whitespace())
                    .filter_map(|tok| std::str::from_utf8(tok).ok()?.parse::<u32>().ok())
                    .any(|found| found == uid)
            })
        }))
    }

    pub fn mark_seen(&mut self, uid: u32) -> io::Result<()> {
        let command = format!("UID STORE {uid} +FLAGS.SILENT (\\Seen)");
        self.command(command.as_bytes()).map(|_| ())
    }

    pub fn mark_unseen(&mut self, uid: u32) -> io::Result<()> {
        let command = format!("UID STORE {uid} -FLAGS.SILENT (\\Seen)");
        self.command(command.as_bytes()).map(|_| ())
    }

    pub fn mark_seen_batch(&mut self, uids: &[u32]) -> io::Result<()> {
        if uids.is_empty() {
            return Ok(());
        }
        for chunk in uids.chunks(200) {
            let set = chunk
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",");
            let command = format!("UID STORE {set} +FLAGS.SILENT (\\Seen)");
            self.command(command.as_bytes())?;
        }
        Ok(())
    }

    pub fn has_capability(&mut self, cap: &str) -> io::Result<bool> {
        if self.capabilities.is_none() {
            let response = self.command(b"CAPABILITY")?;
            let mut caps = Vec::new();
            for line in &response.lines {
                if let Some(rest) = line.strip_prefix(b"* CAPABILITY ") {
                    for token in String::from_utf8_lossy(rest).split_ascii_whitespace() {
                        caps.push(token.to_ascii_uppercase());
                    }
                }
            }
            self.capabilities = Some(caps);
        }
        let target = cap.to_ascii_uppercase();
        Ok(self
            .capabilities
            .as_ref()
            .is_some_and(|caps| caps.iter().any(|item| item == &target)))
    }

    /// 切换当前选中的 IMAP 文件夹（如 Junk/Spam 或切回 INBOX），更新 exists 与 uid_validity。
    pub fn select_mailbox(&mut self, mailbox: &str) -> io::Result<u32> {
        let mut cmd = b"SELECT ".to_vec();
        quote(&mut cmd, mailbox.as_bytes())?;
        let response = self.command(&cmd)?;
        self.exists = response
            .lines
            .iter()
            .find_map(|line| {
                std::str::from_utf8(line)
                    .ok()?
                    .strip_prefix("* ")?
                    .strip_suffix(" EXISTS")?
                    .parse()
                    .ok()
            })
            .unwrap_or_default();
        self.uid_validity = response
            .lines
            .iter()
            .find_map(|line| {
                let line = String::from_utf8_lossy(line);
                let value = line.split_once("[UIDVALIDITY ")?.1.split_once(']')?.0;
                value.parse::<u32>().ok()
            })
            .ok_or_else(|| io::Error::other("切换文件夹后未返回有效 UIDVALIDITY"))?;
        Ok(self.uid_validity)
    }

    /// 查找垃圾箱（Junk/Spam）文件夹名称，供可选垃圾箱验证码扫描使用。
    pub fn find_junk_mailbox(&mut self) -> io::Result<Option<String>> {
        let response = self.command(br#"LIST "" "*""#)?;
        let mut fallback = None;
        for line in &response.lines {
            let text = String::from_utf8_lossy(line);
            let Some(rest) = text.strip_prefix("* LIST ") else {
                continue;
            };
            let Some((attrs, after_attrs)) = rest.strip_prefix('(').and_then(|s| s.split_once(')'))
            else {
                continue;
            };
            let Some(mailbox) = parse_list_mailbox_name(after_attrs.trim()) else {
                continue;
            };
            if attrs
                .split_ascii_whitespace()
                .any(|attr| attr.eq_ignore_ascii_case("\\Junk"))
            {
                return Ok(Some(mailbox));
            }
            if fallback.is_none() && is_known_junk_name(&mailbox) {
                fallback = Some(mailbox);
            }
        }
        Ok(fallback)
    }

    pub fn find_trash_mailbox(&mut self) -> io::Result<Option<String>> {
        let response = self.command(br#"LIST "" "*""#)?;
        let mut fallback = None;
        for line in &response.lines {
            let text = String::from_utf8_lossy(line);
            let Some(rest) = text.strip_prefix("* LIST ") else {
                continue;
            };
            let Some((attrs, after_attrs)) = rest.strip_prefix('(').and_then(|s| s.split_once(')'))
            else {
                continue;
            };
            let Some(mailbox) = parse_list_mailbox_name(after_attrs.trim()) else {
                continue;
            };
            if attrs
                .split_ascii_whitespace()
                .any(|attr| attr.eq_ignore_ascii_case("\\Trash"))
            {
                return Ok(Some(mailbox));
            }
            if fallback.is_none() && is_known_trash_name(&mailbox) {
                fallback = Some(mailbox);
            }
        }
        Ok(fallback)
    }

    /// Safely move a message to Trash using RFC 6851 UID MOVE. Never uses EXPUNGE.
    pub fn move_to_trash(&mut self, uid: u32) -> io::Result<()> {
        if !self.has_capability("MOVE")? {
            return Err(io::Error::other(
                "当前邮箱服务器不支持安全移动（MOVE），请关闭「同步操作到邮箱」或在网页端删除",
            ));
        }
        if !self.uid_exists(uid)? {
            return Ok(());
        }
        let trash = self.find_trash_mailbox()?.ok_or_else(|| {
            io::Error::other("未在服务器找到回收站文件夹，已取消移动以防误删")
        })?;
        let mut cmd = format!("UID MOVE {uid} ").into_bytes();
        quote(&mut cmd, trash.as_bytes())?;
        self.command(&cmd).map(|_| ())
    }

    fn line(&mut self) -> io::Result<Vec<u8>> {
        let mut line = Vec::new();
        let read = (&mut self.reader).take(65_537).read_until(b'\n', &mut line)?;
        if read == 0 || !line.ends_with(b"\n") {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "邮件服务器连接已断开",
            ));
        }
        line.truncate(line.trim_ascii_end().len());
        Ok(line)
    }

    fn command(&mut self, expression: &[u8]) -> io::Result<Response> {
        self.tag = self.tag.wrapping_add(1);
        let tag = format!("A{:08} ", self.tag);
        let tls = self.reader.get_mut();
        tls.write_all(tag.as_bytes())?;
        tls.write_all(expression)?;
        tls.write_all(b"\r\n")?;
        tls.flush()?;
        let deadline = Instant::now() + TIMEOUT;
        let mut response = Response::default();
        let mut remaining: usize = MAX_RESPONSE_BYTES;
        for _ in 0..MAX_RESPONSE_LINES {
            if Instant::now() >= deadline {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "邮件服务器响应超时"));
            }
            let line = self.line()?;
            remaining = remaining
                .checked_sub(line.len())
                .ok_or_else(|| io::Error::other("邮件服务器响应超出安全上限"))?;
            if let Some(status) = line.strip_prefix(tag.as_bytes()) {
                return if status == b"OK" || status.starts_with(b"OK ") {
                    Ok(response)
                } else {
                    let detail = String::from_utf8_lossy(status).into_owned();
                    Err(io::Error::other(detail))
                };
            }
            let line_idx = response.lines.len();
            if let Some(length) = literal_length(&line) {
                if length > MAX_MESSAGE {
                    return Err(io::Error::other("单封邮件数据超出安全上限"));
                }
                remaining = remaining
                    .checked_sub(length)
                    .ok_or_else(|| io::Error::other("邮件服务器响应超出安全上限"))?;
                let mut bytes = vec![0; length];
                self.reader.read_exact(&mut bytes)?;
                response.literals.push((line_idx, bytes));
            }
            response.lines.push(line);
        }
        Err(io::Error::other("邮件服务器响应行数过多"))
    }
}

#[derive(Default)]
struct Response {
    lines: Vec<Vec<u8>>,
    literals: Vec<(usize, Vec<u8>)>,
}

impl Response {
    fn literal_at(&self, line_idx: usize) -> Option<&Vec<u8>> {
        self.literals
            .iter()
            .find(|(idx, _)| *idx == line_idx)
            .map(|(_, bytes)| bytes)
    }
}

fn literal_length(line: &[u8]) -> Option<usize> {
    let line = line.strip_suffix(b"}")?;
    let start = line.iter().rposition(|byte| *byte == b'{')?;
    std::str::from_utf8(&line[start + 1..]).ok()?.parse().ok()
}

fn parse_uid_field(text: &str) -> Option<u32> {
    let mut words = text.split(|ch: char| !ch.is_ascii_alphanumeric());
    while let Some(word) = words.next() {
        if word.eq_ignore_ascii_case("UID") {
            if let Some(next) = words.find(|w| !w.is_empty()) {
                if let Ok(uid) = next.parse::<u32>() {
                    return Some(uid);
                }
            }
        }
    }
    None
}

fn parse_seen_flag(text: &str) -> bool {
    let upper = text.to_ascii_uppercase();
    let Some(pos) = upper.find("FLAGS") else {
        return false;
    };
    let rest = &text[pos + 5..];
    let Some(open) = rest.find('(') else {
        return false;
    };
    let Some(close) = rest[open + 1..].find(')') else {
        return false;
    };
    let flags = &rest[open + 1..open + 1 + close];
    flags
        .split_ascii_whitespace()
        .any(|flag| flag.eq_ignore_ascii_case("\\Seen"))
}

fn parse_internal_date(text: &str) -> Option<String> {
    let upper = text.to_ascii_uppercase();
    let pos = upper.find("INTERNALDATE")?;
    let rest = text[pos + "INTERNALDATE".len()..].trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

fn parse_list_mailbox_name(after_attrs: &str) -> Option<String> {
    // Format: `"/" "Trash"` or `NIL Trash`
    let rest = if let Some(s) = after_attrs.strip_prefix('"') {
        let mut escaped = false;
        let mut end = None;
        for (i, ch) in s.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                end = Some(i);
                break;
            }
        }
        s.get(end? + 1..)?.trim_start()
    } else {
        after_attrs.split_once(char::is_whitespace)?.1.trim_start()
    };
    if rest.is_empty() {
        return None;
    }
    if let Some(inner) = rest.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        Some(inner.replace("\\\"", "\"").replace("\\\\", "\\"))
    } else {
        Some(rest.to_owned())
    }
}

fn is_known_junk_name(name: &str) -> bool {
    let tail = name.rsplit(['/', '.']).next().unwrap_or(name).trim();
    let lower = tail.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "junk"
            | "spam"
            | "bulk mail"
            | "junk e-mail"
            | "junk email"
            | "[gmail]/spam"
            | "垃圾邮件"
            | "&v4nuxl9h-"
            | "&g0wy4vd2-"
    )
}

fn is_known_trash_name(name: &str) -> bool {
    let tail = name.rsplit(['/', '.']).next().unwrap_or(name).trim();
    let lower = tail.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "trash"
            | "deleted"
            | "deleted messages"
            | "deleted items"
            | "bin"
            | "[gmail]/trash"
            | "[gmail]/bin"
            | "已删除"
            | "垃圾箱"
            | "废纸篓"
            | "&xfjt0zab-"
            | "&g0wy4vd2-"
            | "&v4nuxl9h-"
    )
}

fn quote(output: &mut Vec<u8>, value: &[u8]) -> io::Result<()> {
    if value.iter().any(|byte| matches!(byte, 0 | b'\r' | b'\n')) {
        return Err(io::Error::other("IMAP 参数包含非法控制字符"));
    }
    output.push(b'"');
    for &byte in value {
        if matches!(byte, b'"' | b'\\') {
            output.push(b'\\');
        }
        output.push(byte);
    }
    output.push(b'"');
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fetch_metadata_fields() {
        let line = r#"* 12 FETCH (UID 456 FLAGS (\Seen \Recent) INTERNALDATE "07-Dec-2026 03:45:00 +0800" BODY[HEADER.FIELDS (SUBJECT FROM DATE)] {42}"#;
        assert_eq!(parse_uid_field(line), Some(456));
        assert!(parse_seen_flag(line));
        assert_eq!(
            parse_internal_date(line).as_deref(),
            Some("07-Dec-2026 03:45:00 +0800")
        );
    }

    #[test]
    fn parses_list_mailbox_names() {
        assert_eq!(
            parse_list_mailbox_name(r#""/" "Deleted Messages""#).as_deref(),
            Some("Deleted Messages")
        );
        assert!(is_known_trash_name("Deleted Messages"));
        assert!(is_known_trash_name("INBOX/Trash"));
        assert!(is_known_trash_name("&XfJT0ZAB-"));
    }
}
