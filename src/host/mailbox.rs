//! 仅在首条消息到达时唤醒主线程。取出批次后释放锁，再分发给各模块。
use std::{
    collections::VecDeque,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::WindowsAndMessaging::{MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW},
};

pub(crate) struct Mailbox<T> {
    queue: Mutex<VecDeque<T>>,
    pending: AtomicBool,
    thread: u32,
    message: u32,
    limit: usize,
    dropped: AtomicUsize,
    merged: AtomicUsize,
}

impl<T> Mailbox<T> {
    pub fn new(thread: u32, message: u32, limit: usize) -> Self {
        Self {
            queue: Mutex::default(),
            pending: AtomicBool::new(false),
            thread,
            message,
            limit,
            dropped: AtomicUsize::new(0),
            merged: AtomicUsize::new(0),
        }
    }
    pub fn send(
        &self,
        value: T,
        replace: impl Fn(&T, &T) -> bool,
        disposable: impl Fn(&T) -> bool,
    ) {
        let mut queue = self.queue.lock().unwrap();
        let wake = queue.is_empty();
        if let Some(index) = queue.iter().position(|old| replace(old, &value)) {
            queue.remove(index);
            self.merged.fetch_add(1, Ordering::Relaxed);
        } else if queue.len() >= self.limit {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            if let Some(i) = queue.iter().position(disposable) {
                queue.remove(i);
            } else {
                // 全部为必须按序处理的事件时保留已接收项，避免覆盖已排队的操作。
                return;
            }
        }
        queue.push_back(value);
        self.pending.store(true, Ordering::Release);
        if wake {
            self.wake();
        }
    }
    fn wake(&self) {
        if self.thread != 0 {
            let _ = unsafe { PostThreadMessageW(self.thread, self.message, WPARAM(0), LPARAM(0)) };
        }
    }
    pub fn take(&self) -> Vec<T> {
        let mut queue = self.queue.lock().unwrap();
        let n = queue.len().min(32);
        let batch = queue.drain(..n).collect();
        self.pending.store(!queue.is_empty(), Ordering::Release);
        if !queue.is_empty() {
            self.wake();
        }
        batch
    }
    // 托盘菜单等模态循环可能消费线程消息。只在仍有待处理数据且原唤醒已丢失时补发。
    pub fn recover(&self) {
        if self.pending.load(Ordering::Acquire) {
            let mut msg = MSG::default();
            if !unsafe { PeekMessageW(&mut msg, None, self.message, self.message, PM_NOREMOVE) }
                .as_bool()
            {
                self.wake();
            }
        }
    }
    #[cfg(debug_assertions)]
    pub fn stats(&self) -> (usize, usize, usize) {
        (
            self.queue.lock().unwrap().len(),
            self.merged.load(Ordering::Relaxed),
            self.dropped.load(Ordering::Relaxed),
        )
    }
}
