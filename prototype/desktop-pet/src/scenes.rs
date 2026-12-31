//! 本地场景模拟。开始和结束配对，交互打断后丢弃旧场景。
use crate::behavior::{Body, Pose};
#[derive(Default)]
pub struct Scenes {
    pub active: Option<usize>,
    last: u64,
}
impl Scenes {
    pub fn accept(&mut self, b: &mut Body, seq: u64, command: usize, quiet: bool) {
        if seq <= self.last {
            return;
        }
        self.last = seq;
        if quiet
            || b.press.is_some()
            || b.dragging
            || (!b.preview
                && matches!(
                    b.pose,
                    Pose::Held | Pose::Fall | Pose::Land | Pose::Pet | Pose::Wake
                ))
        {
            return;
        }
        let slot = command / 2;
        let start = command.is_multiple_of(2);
        if slot >= 4
            || (start && self.active == Some(slot))
            || (!start && self.active != Some(slot))
        {
            return;
        }
        self.active = start.then_some(slot);
        let (pose, reason) = [
            (Pose::Wave, "进入灵动岛"),
            (Pose::Land, "离开灵动岛"),
            (Pose::Music, "播放音乐"),
            (Pose::Idle, "暂停音乐"),
            (Pose::Work, "开始专注"),
            (Pose::Stretch, "结束专注"),
            (Pose::Think, "等待消息"),
            (Pose::Hearts, "收到回应"),
        ][command];
        b.reset();
        b.enter(pose, reason);
    }
    pub fn holds(&mut self, b: &mut Body, quiet: bool) -> bool {
        if self.active.is_none() {
            return false;
        }
        if quiet
            || b.preview
            || b.press.is_some()
            || matches!(b.pose, Pose::Pet | Pose::Held | Pose::Fall)
        {
            self.active = None;
            if quiet
                && !b.preview
                && matches!(b.pose, Pose::Wave | Pose::Music | Pose::Think | Pose::Work)
            {
                b.reset();
            }
            return false;
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suppress_duplicate_stale_and_unmatched_events() {
        let mut b = Body::default();
        let mut scenes = Scenes::default();
        scenes.accept(&mut b, 3, 2, false);
        b.age = 1.;
        scenes.accept(&mut b, 4, 2, false);
        scenes.accept(&mut b, 2, 3, false);
        scenes.accept(&mut b, 5, 7, false);
        assert_eq!((b.pose, b.age), (Pose::Music, 1.));
        scenes.accept(&mut b, 6, 3, false);
        assert_eq!(b.pose, Pose::Idle);
        assert!(!scenes.holds(&mut b, false));
    }
    #[test]
    fn silence_and_direct_interaction_cancel() {
        let mut b = Body::default();
        let mut scenes = Scenes::default();
        scenes.accept(&mut b, 1, 6, false);
        assert!(!scenes.holds(&mut b, true));
        scenes.accept(&mut b, 2, 7, false);
        assert_eq!(b.pose, Pose::Idle);
        scenes.accept(&mut b, 3, 4, false);
        b.touch();
        assert!(!scenes.holds(&mut b, false));
        assert_eq!(b.pose, Pose::Pet);
    }
}
