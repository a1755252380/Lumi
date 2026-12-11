use std::{
    collections::HashSet,
    fs,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::mpsc::{self, RecvTimeoutError, SyncSender, TryRecvError},
    thread,
    time::{Duration, UNIX_EPOCH},
};

use lumi_core::{
    config::AppConfig,
    event::{LumiEvent, RecentFileEntry},
};
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize, IPersistFile, STGM_READ,
        },
        UI::Shell::{IShellLinkW, ShellLink},
    },
    core::{Interface, PCWSTR},
};

use crate::{
    host::EventSink,
    runtime::{ModuleAction, ProviderModule, RuntimeContext},
};

#[derive(Default)]
pub struct RecentFilesProvider {
    refresh: Option<SyncSender<()>>,
}

impl ProviderModule for RecentFilesProvider {
    fn id(&self) -> &'static str {
        "recent_files"
    }

    fn on_config(
        &mut self,
        config: &AppConfig,
        previous: Option<&AppConfig>,
        ctx: &mut RuntimeContext<'_>,
    ) {
        if previous.is_some_and(|old| old.recent_files == config.recent_files) {
            return;
        }
        self.refresh = None;
        if config.recent_files.enabled {
            let max_items = config.recent_files.max_items.min(6) as usize;
            let events = ctx.events.clone();
            let (sender, receiver) = mpsc::sync_channel(1);
            match thread::Builder::new()
                .name("aether-recent-files".into())
                .spawn(move || worker(max_items, receiver, &events))
            {
                Ok(_) => self.refresh = Some(sender),
                Err(error) => eprintln!("Unable to start recent files worker: {error}"),
            }
        }
    }

    fn on_action(&mut self, action: &ModuleAction, _: &mut RuntimeContext<'_>) -> bool {
        let ModuleAction::Command {
            target: "recent_files",
            name,
        } = action
        else {
            return false;
        };
        if name != "refresh" {
            return false;
        }
        if let Some(refresh) = &self.refresh {
            let _ = refresh.try_send(());
        }
        true
    }
}

struct Apartment;

impl Apartment {
    fn initialize() -> Option<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .ok()?;
        Some(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn worker(max_items: usize, receiver: mpsc::Receiver<()>, events: &EventSink) {
    let apartment = Apartment::initialize();
    let directory = std::env::var_os("APPDATA")
        .map(|path| PathBuf::from(path).join(r"Microsoft\Windows\Recent"));
    let mut previous = None;
    loop {
        let files = match (&apartment, &directory) {
            (Some(_), Some(directory)) => scan(directory, max_items),
            _ => Vec::new(),
        };
        let pending = match receiver.try_recv() {
            Ok(()) => true,
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => break,
        };
        if previous.as_ref() != Some(&files) {
            previous = Some(files.clone());
            events.send(LumiEvent::RecentFilesUpdated(files));
        }
        if !pending
            && matches!(
                receiver.recv_timeout(Duration::from_secs(15)),
                Err(RecvTimeoutError::Disconnected)
            )
        {
            break;
        }
    }
}

fn scan(directory: &Path, max_items: usize) -> Vec<RecentFileEntry> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut links: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.extension()?.eq_ignore_ascii_case("lnk") {
                return None;
            }
            Some((entry.metadata().ok()?.modified().ok()?, path))
        })
        .collect();
    links.sort_unstable_by(|(a_time, a_path), (b_time, b_path)| {
        b_time.cmp(a_time).then_with(|| a_path.cmp(b_path))
    });
    let mut seen = HashSet::new();
    links
        .into_iter()
        .take(48)
        .filter_map(|(modified, link)| {
            let path = target(&link)?;
            let name = path.file_name()?.to_string_lossy().into_owned();
            let extension = path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default();
            if name.starts_with("~$")
                || extension.eq_ignore_ascii_case("tmp")
                || extension.eq_ignore_ascii_case("lnk")
                || !path.is_file()
            {
                return None;
            }
            let ext: String = extension
                .chars()
                .flat_map(char::to_uppercase)
                .take(4)
                .collect();
            let path = path.to_str()?.to_owned();
            if !seen.insert(path.to_lowercase()) {
                return None;
            }
            Some(RecentFileEntry {
                name,
                ext: if ext.is_empty() { "FILE".into() } else { ext },
                path,
                // The shortcut's write time records the open, even for an old target file.
                modified_unix: modified.duration_since(UNIX_EPOCH).ok()?.as_secs(),
            })
        })
        .take(max_items)
        .collect()
}

pub(crate) fn locate(path: &str) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;

    if Path::new(path).is_file() {
        // Explorer expects the switch and the separately quoted file path as one argument.
        std::process::Command::new("explorer.exe")
            .raw_arg(format!(r#"/select,"{path}""#))
            .spawn()?;
    }
    Ok(())
}

fn target(path: &Path) -> Option<PathBuf> {
    let link: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let file: IPersistFile = link.cast().ok()?;
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    unsafe { file.Load(PCWSTR(path.as_ptr()), STGM_READ) }.ok()?;
    let mut buffer = vec![0u16; 32768];
    unsafe { link.GetPath(&mut buffer, null_mut(), 0) }.ok()?;
    let length = buffer.iter().position(|&ch| ch == 0)?;
    if length == 0 {
        return None;
    }
    let target = PathBuf::from(String::from_utf16(&buffer[..length]).ok()?);
    target.is_absolute().then_some(target)
}
