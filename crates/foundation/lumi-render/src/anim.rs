use std::time::{Duration, Instant};

use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::Threading::{
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CancelWaitableTimer, CreateWaitableTimerExW,
            SYNCHRONIZATION_SYNCHRONIZE, SetWaitableTimer, TIMER_MODIFY_STATE,
        },
    },
    core::Result,
};

pub fn frame_interval(refresh_hz: u32) -> Duration {
    Duration::from_nanos(1_000_000_000 / u64::from(refresh_hz.clamp(60, 240)))
}

/// A one-shot timer owned by the UI thread for the lifetime of a frame sequence.
pub struct FrameTimer {
    handle: HANDLE,
    interval: Duration,
    deadline: Instant,
}

impl FrameTimer {
    pub fn new(refresh_hz: u32, now: Instant) -> Result<Self> {
        let handle = unsafe {
            CreateWaitableTimerExW(
                None,
                None,
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                (SYNCHRONIZATION_SYNCHRONIZE | TIMER_MODIFY_STATE).0,
            )?
        };
        let mut timer = Self {
            handle,
            interval: frame_interval(refresh_hz),
            deadline: now,
        };
        timer.schedule_next(now)?;
        Ok(timer)
    }

    pub fn handle(&self) -> HANDLE {
        self.handle
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    pub fn remaining(&self, now: Instant) -> Duration {
        self.deadline.saturating_duration_since(now)
    }

    pub fn schedule_next(&mut self, now: Instant) -> Result<()> {
        self.deadline += self.interval;
        if self.deadline <= now {
            self.deadline = now + self.interval;
        }
        // Relative waitable timer deadlines are negative 100 ns units.
        let ticks = self
            .deadline
            .saturating_duration_since(Instant::now())
            .as_nanos();
        let due = -(ticks.div_ceil(100).max(1) as i64);
        unsafe { SetWaitableTimer(self.handle, &due, 0, None, None, false) }
    }
}

impl Drop for FrameTimer {
    fn drop(&mut self) {
        unsafe {
            let _ = CancelWaitableTimer(self.handle);
            let _ = CloseHandle(self.handle);
        }
    }
}

#[derive(Default)]
pub struct Frames {
    dirty: bool,
    animating: bool,
}

impl Frames {
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }
    pub fn animate(&mut self, active: bool) {
        self.animating = active;
    }
    pub fn interval(&self) -> Option<Duration> {
        self.animating.then(|| frame_interval(60))
    }
    pub fn take_frame(&mut self) -> bool {
        std::mem::take(&mut self.dirty) || self.animating
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_resolution_timer_signals_and_can_be_rearmed() -> Result<()> {
        use windows::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject};

        let mut timer = FrameTimer::new(144, Instant::now())?;
        assert_eq!(
            unsafe { WaitForSingleObject(timer.handle(), 1_000) },
            WAIT_OBJECT_0
        );
        timer.schedule_next(Instant::now())?;
        assert_eq!(
            unsafe { WaitForSingleObject(timer.handle(), 1_000) },
            WAIT_OBJECT_0
        );
        Ok(())
    }

    #[test]
    fn intervals_track_refresh_rate_without_rounding_to_milliseconds() {
        for (hz, nanos) in [
            (0, 16_666_666),
            (59, 16_666_666),
            (60, 16_666_666),
            (120, 8_333_333),
            (144, 6_944_444),
            (240, 4_166_666),
            (360, 4_166_666),
        ] {
            assert_eq!(frame_interval(hz), Duration::from_nanos(nanos));
        }
    }
}
