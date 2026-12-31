use std::os::windows::ffi::OsStrExt;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
};
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
pub type Position = (i32, i32, i32);
pub enum Job {
    Reload,
    Save(Position),
    Habit(Option<u8>),
}
pub enum Reply {
    Profile(u32, f32),
    Error(String),
    Saved,
    HabitSaved,
}
pub fn load(p: &Path) -> io::Result<Position> {
    let s = fs::read_to_string(p)?;
    let v: Vec<_> = s
        .split_whitespace()
        .map(str::parse::<i32>)
        .collect::<Result<_, _>>()
        .map_err(|_| io::ErrorKind::InvalidData)?;
    match v[..] {
        [x, y, n @ 96..=288] if x.abs_diff(0) < 100000 && y.abs_diff(0) < 100000 => Ok((x, y, n)),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}
fn save(p: &Path, (x, y, n): Position) -> io::Result<()> {
    replace(p, &format!("{x} {y} {n}"))
}
pub fn habit(p: &Path) -> io::Result<Option<u8>> {
    let text = match fs::read_to_string(p) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    match text.trim().parse::<u8>() {
        Ok(n @ 0..=12) => Ok(Some(n)),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}
fn save_habit(p: &Path, value: Option<u8>) -> io::Result<()> {
    // 保留损坏的统计文件，不因启动或切换开关覆盖原件。
    let old = habit(p)?;
    match value {
        Some(n) => replace(p, &n.to_string()),
        None if old.is_some() => fs::remove_file(p),
        None => Ok(()),
    }
}
fn replace(p: &Path, text: &str) -> io::Result<()> {
    let tmp = p.with_extension("tmp");
    fs::write(&tmp, text)?;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    // SAFETY: 两个零结尾路径在调用期间有效；同目录替换失败时保留旧文件。
    if unsafe {
        MoveFileExW(
            wide(&tmp).as_ptr(),
            wide(p).as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
fn profile(s: &str) -> Option<(u32, f32)> {
    let mut v = s.split_whitespace();
    let c = v.next()?;
    let speed = v.next()?.parse::<f32>().ok()?;
    if c.len() != 6 || v.next().is_some() || !(0.5..=2.).contains(&speed) {
        return None;
    }
    Some((u32::from_str_radix(c, 16).ok()?, speed))
}
pub fn worker(
    dir: PathBuf,
    locked: bool,
) -> (Sender<Job>, Receiver<Reply>, std::thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel();
    let (s, r) = mpsc::channel();
    let h = std::thread::spawn(move || {
        let p = dir.join("position.txt");
        while let Ok(job) = rx.recv() {
            let value = match job {
                Job::Habit(value) => match save_habit(&dir.join("habit.txt"), value) {
                    Ok(()) => Reply::HabitSaved,
                    Err(e) => Reply::Error(format!("habit.txt 未更新，请检查原件并重试。{e}")),
                },
                Job::Save(pos) => {
                    if locked {
                        Reply::Error("position.txt 已损坏，保留原件，本次不保存".into())
                    } else {
                        match save(&p, pos) {
                            Ok(()) => Reply::Saved,
                            Err(e) => Reply::Error(format!("position.txt 保存失败 {e}")),
                        }
                    }
                }
                Job::Reload => match fs::read_to_string(dir.join("sprout.txt"))
                    .ok()
                    .and_then(|v| profile(&v))
                {
                    Some((c, f)) => Reply::Profile(c, f),
                    None => Reply::Error("sprout.txt 无效，保留上次配色和呼吸速度".into()),
                },
            };
            if s.send(value).is_err() {
                break;
            }
        }
    });
    (tx, r, h)
}
#[test]
fn bad_profile() {
    assert!(profile("123456 NaN").is_none());
    assert!(profile("xyz 1").is_none());
    assert_eq!(profile("abcdef 1"), Some((0xabcdef, 1.)));
}
#[test]
fn position_roundtrip() {
    let p = std::env::temp_dir().join(format!("lumipet-{}.test", std::process::id()));
    save(&p, (-55, 23, 144)).unwrap();
    save(&p, (-75, 23, 144)).unwrap();
    assert_eq!(load(&p).unwrap(), (-75, 23, 144));
    fs::write(&p, "bad").unwrap();
    assert!(load(&p).is_err());
    fs::remove_file(p).unwrap();
}
#[test]
fn reload_and_protect_damaged_state() {
    let d = std::env::temp_dir().join(format!(
        "LumiPet-reload-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&d).unwrap();
    let f = d.join("sprout.txt");
    let p = d.join("position.txt");
    fs::write(&p, "damaged").unwrap();
    let (tx, rx, handle) = worker(d.clone(), true);
    for (text, valid) in [("ff00aa 1", true), ("bad", false), ("abcdef 2", true)] {
        fs::write(&f, text).unwrap();
        tx.send(Job::Reload).unwrap();
        assert_eq!(matches!(rx.recv().unwrap(), Reply::Profile(..)), valid);
    }
    tx.send(Job::Save((0, 0, 144))).unwrap();
    assert!(matches!(rx.recv().unwrap(), Reply::Error(_)));
    drop(tx);
    handle.join().unwrap();
    assert_eq!(fs::read_to_string(&p).unwrap(), "damaged");
    fs::remove_file(p).unwrap();
    fs::remove_file(f).unwrap();
    fs::remove_dir(d).unwrap();
}

#[test]
fn habit_roundtrip_and_corruption() {
    let p = std::env::temp_dir().join(format!(
        "LumiPet-habit-{}-{}.txt",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    assert_eq!(habit(&p).unwrap(), None);
    save_habit(&p, Some(4)).unwrap();
    assert_eq!(habit(&p).unwrap(), Some(4));
    save_habit(&p, Some(0)).unwrap();
    assert_eq!(habit(&p).unwrap(), Some(0));
    save_habit(&p, None).unwrap();
    assert!(!p.exists());
    fs::write(&p, "invalid").unwrap();
    assert!(save_habit(&p, None).is_err());
    assert!(save_habit(&p, Some(1)).is_err());
    assert_eq!(fs::read_to_string(&p).unwrap(), "invalid");
    fs::remove_file(&p).unwrap();
}
