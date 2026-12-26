use super::{Arc, Ordering, Reply, io, mpsc, thread};
use std::{
    collections::VecDeque,
    sync::{Mutex, atomic::AtomicU64},
};

pub(super) struct Cache<T> {
    entries: VecDeque<(String, T, usize)>,
    bytes: usize,
    limit: usize,
    count: usize,
}

impl<T: Clone> Cache<T> {
    pub fn new(count: usize, limit: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            bytes: 0,
            limit,
            count,
        }
    }
    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }
    pub fn get(&mut self, key: &str) -> Option<T> {
        let i = self.entries.iter().position(|e| e.0 == key)?;
        let entry = self.entries.remove(i)?;
        let value = entry.1.clone();
        self.entries.push_back(entry);
        Some(value)
    }
    pub fn insert(&mut self, key: String, value: T, bytes: usize) {
        if let Some(i) = self.entries.iter().position(|e| e.0 == key)
            && let Some(old) = self.entries.remove(i)
        {
            self.bytes -= old.2;
        }
        if bytes > self.limit {
            return;
        }
        while self.entries.len() >= self.count || self.bytes > self.limit - bytes {
            let Some(old) = self.entries.pop_front() else {
                return;
            };
            self.bytes -= old.2;
        }
        self.bytes += bytes;
        self.entries.push_back((key, value, bytes));
    }
}

type Job = Box<dyn FnOnce() -> Reply + Send>;
type Slot = Arc<Mutex<Option<Job>>>;

// 每种读取只保留最新等待项。独立的图片线程避免网络慢时挡住正文和用户操作。
pub(super) struct Latest {
    slot: Slot,
    wake: mpsc::SyncSender<()>,
}
impl Latest {
    fn new(name: &str, tx: mpsc::SyncSender<Reply>) -> io::Result<Self> {
        let slot: Slot = Arc::default();
        let pending = slot.clone();
        let (wake, rx) = mpsc::sync_channel(1);
        thread::Builder::new().name(name.into()).spawn(move || {
            while rx.recv().is_ok() {
                let job = pending.lock().unwrap().take();
                if let Some(job) = job
                    && tx.send(job()).is_err()
                {
                    break;
                }
            }
        })?;
        Ok(Self { slot, wake })
    }
    pub fn submit(&self, job: impl FnOnce() -> Reply + Send + 'static) {
        *self.slot.lock().unwrap() = Some(Box::new(job));
        let _ = self.wake.try_send(());
    }
    fn cancel(&self) {
        self.slot.lock().unwrap().take();
    }
}

pub(super) struct Jobs {
    pub list: Latest,
    pub body: Latest,
    pub images: Latest,
    pub generation: Arc<AtomicU64>,
    actions: mpsc::SyncSender<Job>,
    pub busy: std::cell::Cell<bool>,
}
impl Jobs {
    pub fn new(tx: mpsc::SyncSender<Reply>) -> io::Result<Self> {
        let list = Latest::new("lumi-mail-list", tx.clone())?;
        let body = Latest::new("lumi-mail-body", tx.clone())?;
        let images = Latest::new("lumi-mail-images", tx.clone())?;
        let (actions, rx) = mpsc::sync_channel::<Job>(32);
        // 已确认的写操作按顺序完成，面板关闭后也不丢弃已排队的用户操作。
        thread::Builder::new()
            .name("lumi-mail-actions".into())
            .spawn(move || {
                for job in rx {
                    let _ = tx.send(job());
                }
            })?;
        Ok(Self {
            list,
            body,
            images,
            generation: Arc::default(),
            actions,
            busy: Default::default(),
        })
    }
    pub fn action(&self, job: impl FnOnce() -> Reply + Send + 'static) {
        if self.actions.try_send(Box::new(job)).is_err() {
            self.busy.set(true);
        }
    }
    pub fn cancel_detail(&self) -> u64 {
        let seq = self
            .generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        self.body.cancel();
        self.images.cancel();
        seq
    }
}
impl Drop for Jobs {
    fn drop(&mut self) {
        self.cancel_detail();
        self.list.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_stays_bounded_and_evicts_least_recently_used() {
        let mut c = Cache::new(3, 10);
        for i in 0..10000 {
            c.insert(i.to_string(), i, 3);
            assert!(c.bytes <= 10 && c.entries.len() <= 3);
        }
        assert_eq!(c.get("9997"), Some(9997));
        c.insert("x".into(), 1, 4);
        assert_eq!(c.get("9998"), None);
        assert_eq!(c.get("9997"), Some(9997));
        c.insert("x".into(), 1, 11);
        assert_eq!(c.bytes, 6);
        c.clear();
        assert_eq!(c.bytes, 0);
    }
    #[test]
    fn stalled_image_worker_keeps_last_request() {
        let (tx, rx) = mpsc::sync_channel(1);
        let jobs = Jobs::new(tx).unwrap();
        let (block, wait) = mpsc::channel();
        let (start, started) = mpsc::channel();
        let reply = |seq| Reply::Images {
            seq,
            key: String::new(),
            images: Arc::default(),
        };
        jobs.images.submit(move || {
            start.send(()).unwrap();
            wait.recv().unwrap();
            reply(0)
        });
        started
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap();
        for seq in 1..=10000 {
            jobs.cancel_detail();
            jobs.images.submit(move || reply(seq));
        }
        block.send(()).unwrap();
        for expected in [0, 10000] {
            assert!(
                matches!(rx.recv_timeout(std::time::Duration::from_secs(3)),Ok(Reply::Images{seq,..}) if seq==expected)
            );
        }
    }
    #[test]
    fn preview_limits_dimensions_and_rejects_bad_input() {
        assert!(super::super::thumbnail(&[1, 2, 3]).is_none());
        for (w, h, expected) in [
            (10, 10, None),
            (9000, 22, None),
            (1440, 768, Some((720, 384))),
            (60, 40, Some((60, 40))),
        ] {
            let mut bytes = io::Cursor::new(Vec::new());
            image::RgbaImage::new(w, h)
                .write_to(&mut bytes, image::ImageFormat::Png)
                .unwrap();
            assert_eq!(
                super::super::thumbnail(bytes.get_ref()).map(|i| i.dimensions()),
                expected
            );
        }
    }
}
