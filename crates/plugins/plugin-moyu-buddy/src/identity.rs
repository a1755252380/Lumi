//! 所有识别、归档和持久化均运行在插件工作线程。
use crate::{
    camera::CapturedFrame,
    detector::{Detection, FrameAnalysis, iou},
    profiles::{MAX_OWNER_ANCHORS, Profiles, Risk, best},
    sface,
};
use ort::session::Session;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub struct ArchivePerson {
    pub id: i32,
    pub risk: Risk,
    pub photo: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct ArchiveSnapshot {
    pub owner_enrolled: bool,
    pub anchor_count: usize,
    pub pool_count: usize,
    pub owner_photo: Vec<u8>,
    pub people: Vec<ArchivePerson>,
}

#[derive(Clone, Debug)]
pub struct LiveFaceTag {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub label: String,
    /// 0=中性/普通人脸(蓝), 1=本人/安全(绿), 2=观察/录入中(琥珀), 3=高危/未知/警戒区(红)
    pub kind: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrackIdentity {
    Owner,
    Person { id: i32, risk: Risk },
    Unknown,
}

struct EnrollmentSession {
    start: Instant,
    samples: Vec<Vec<f32>>,
    staged_photo: Vec<u8>,
    /// true 表示在已有本人特征上追加新姿态（采集 3 帧），false 表示全量录入/重录（采集 5 帧）。
    append: bool,
    target_samples: usize,
}

#[derive(Default)]
pub struct Identity {
    path: Option<PathBuf>,
    db: Profiles,
    session: Option<Session>,
    blocked: bool,
    enrollment: Option<EnrollmentSession>,
    owner_thumbnail: Vec<u8>,
    archive_rev: u64,
    alone: Option<Instant>,
    last_frame: Option<Instant>,
    learned: Option<Instant>,
    tracks: Vec<Track>,
    selected: usize,
    pub warning: bool,
    pub status: String,
    pub ready: bool,
}
struct Track {
    face: Detection,
    start: Instant,
    initial: f32,
    checked: Instant,
    owner: bool,
    identity: TrackIdentity,
}
impl Identity {
    pub fn new(dir: Option<PathBuf>) -> Self {
        let path = dir.map(|p| p.join("sface-v1.bin"));
        let db = path.as_deref().map(Profiles::load).transpose();
        let blocked = db.is_err();
        Self {
            path,
            blocked,
            db: db.ok().flatten().unwrap_or_default(),
            archive_rev: 1,
            ..Default::default()
        }
    }
    pub fn reset(&mut self) {
        self.status.clear();
        self.enrollment = None;
        self.last_frame = None;
        self.alone = None;
        self.tracks.clear();
        self.warning = false;
        self.ready = false;
    }
    pub fn suspend(&mut self, clear_pending: bool) {
        self.reset();
        self.session = None;
        if clear_pending {
            let prev_len = self.db.people.len();
            self.db.people.retain(|p| p.risk != Risk::Pending);
            let mut changed = self.db.people.len() != prev_len;
            self.selected = 0;
            for p in &mut self.db.people {
                if !p.thumbnail.is_empty() {
                    p.thumbnail.clear();
                    changed = true;
                }
            }
            if !self.owner_thumbnail.is_empty() {
                self.owner_thumbnail.clear();
                changed = true;
            }
            if changed {
                self.bump_archive();
            }
        }
    }
    fn bump_archive(&mut self) {
        self.archive_rev = self.archive_rev.wrapping_add(1).max(1);
    }
    pub fn archive_rev(&self) -> u64 {
        self.archive_rev
    }
    pub fn archive_snapshot(&self) -> ArchiveSnapshot {
        ArchiveSnapshot {
            owner_enrolled: !self.db.anchors.is_empty(),
            anchor_count: self.db.anchors.len(),
            pool_count: self.db.pool.len(),
            owner_photo: self.owner_thumbnail.clone(),
            people: self
                .db
                .people
                .iter()
                .map(|p| ArchivePerson {
                    id: p.id,
                    risk: p.risk,
                    photo: p.thumbnail.clone(),
                })
                .collect(),
        }
    }
    /// 生成当前帧实时画面上的人脸识别标签（用于叠加在预览画布与检测框上）。
    pub fn live_tags(&self, analysis: &FrameAnalysis, identity_enabled: bool) -> Vec<LiveFaceTag> {
        if let Some(enr) = &self.enrollment {
            let done = enr.samples.len();
            let total = enr.target_samples;
            let prefix = if enr.append { "补充姿态" } else { "录入本人" };
            return analysis
                .detections
                .iter()
                .take(6)
                .map(|d| LiveFaceTag {
                    x1: d.x1,
                    y1: d.y1,
                    x2: d.x2,
                    y2: d.y2,
                    label: format!("{prefix} {done}/{total} · {:.0}%", d.score * 100.0),
                    kind: 2,
                })
                .collect();
        }
        if identity_enabled && !self.db.anchors.is_empty() && !self.tracks.is_empty() {
            return self
                .tracks
                .iter()
                .map(|t| {
                    let pct = (t.face.score * 100.0).clamp(0.0, 100.0);
                    let (label, kind) = match t.identity {
                        TrackIdentity::Owner => (format!("本人 · {pct:.0}%"), 1),
                        TrackIdentity::Person { id, risk } => {
                            let kind = match risk {
                                Risk::Danger => 3,
                                Risk::Alert => 2,
                                Risk::Safe => 1,
                                Risk::Pending => 3,
                            };
                            (format!("人物 #{id} {} · {pct:.0}%", risk.name()), kind)
                        }
                        TrackIdentity::Unknown => (format!("未知人物 · {pct:.0}%"), 3),
                    };
                    LiveFaceTag {
                        x1: t.face.x1,
                        y1: t.face.y1,
                        x2: t.face.x2,
                        y2: t.face.y2,
                        label,
                        kind,
                    }
                })
                .collect();
        }
        analysis
            .detections
            .iter()
            .take(6)
            .map(|d| {
                let pct = (d.score * 100.0).clamp(0.0, 100.0);
                let (label, kind) = if d.in_roi {
                    (format!("警戒区目标 · {pct:.0}%"), 3)
                } else {
                    (format!("人脸 · {pct:.0}%"), 0)
                };
                LiveFaceTag {
                    x1: d.x1,
                    y1: d.y1,
                    x2: d.x2,
                    y2: d.y2,
                    label,
                    kind,
                }
            })
            .collect()
    }
    pub fn alone_confirmed(&self) -> bool {
        self.alone.is_some()
    }
    pub fn enrolling(&self) -> bool {
        self.enrollment.is_some()
    }
    pub fn cancel(&mut self) {
        if self.enrollment.take().is_some() {
            self.status.clear();
        }
    }
    pub fn view(&self) -> (String, i32, String, Vec<u8>) {
        let status = if self.blocked {
            "档案无法解密，已停用识别，可清空后重新录入".into()
        } else if self.db.anchors.is_empty() && !self.enrolling() && self.status.is_empty() {
            "请独自面对摄像头，点击录入本人 · 特征仅在本机加密保存".into()
        } else if self.status.is_empty() {
            "身份守护中".into()
        } else {
            self.status.clone()
        };
        let Some(p) = self.db.people.get(self.selected) else {
            return (status, 0, "暂无人物".into(), vec![]);
        };
        (
            status,
            p.id,
            format!(
                "人物 {} · {}  {}/{}",
                p.id,
                p.risk.name(),
                self.selected + 1,
                self.db.people.len()
            ),
            p.thumbnail.clone(),
        )
    }
    fn commit(&mut self, next: Profiles) -> Result<(), &'static str> {
        if self.blocked {
            return Err("无法解密，原档案已保留");
        }
        let path = self.path.as_deref().ok_or("缺少插件数据目录")?;
        next.save(path).map_err(|_| "加密保存失败，已保留原档案")?;
        self.db = next;
        self.selected = self.selected.min(self.db.people.len().saturating_sub(1));
        self.bump_archive();
        Ok(())
    }
    pub fn action(
        &mut self,
        action: &str,
        id: i32,
        enabled: bool,
    ) -> Result<&'static str, &'static str> {
        if action == "refresh" {
            return Ok("");
        }
        if action == "clear" {
            let path = self.path.as_deref().ok_or("缺少插件数据目录")?;
            for file in [path.with_extension("tmp"), path.to_owned()] {
                if let Err(e) = std::fs::remove_file(file)
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    return Err("删除失败，请检查目录权限");
                }
            }
            self.reset();
            self.session = None;
            self.status.clear();
            self.db = Profiles::default();
            self.owner_thumbnail.clear();
            self.blocked = false;
            self.selected = 0;
            self.bump_archive();
            return Ok("已清空全部身份数据");
        }
        if action == "next" {
            self.selected = (self.selected + 1) % self.db.people.len().max(1);
            return Ok("");
        }
        if action == "rollback" {
            self.reset();
            let mut next = self.db.clone();
            next.pool.clear();
            self.learned = Some(Instant::now());
            self.commit(next)?;
            return Ok("已回退到初始本人特征");
        }
        if action == "delete" {
            self.reset();
            let mut next = self.db.clone();
            let i = next
                .people
                .iter()
                .position(|p| p.id == id)
                .ok_or("档案已失效")?;
            next.people.remove(i);
            self.commit(next)?;
            return Ok("已删除该人物档案");
        }
        if action == "enroll" || action == "re-enroll" || action == "append-owner" {
            if !enabled {
                return Err("请先启用身份识别并恢复望风");
            }
            if self.blocked || self.path.is_none() {
                return Err("档案不可用");
            }
            self.reset();
            if action == "enroll" && !self.db.anchors.is_empty() {
                return Err("重新录入前请先清空身份数据");
            }
            if action == "append-owner" {
                if self.db.anchors.is_empty() {
                    return Err("请先录入本人后再补充姿态");
                }
                if self.db.anchors.len() >= MAX_OWNER_ANCHORS {
                    return Err("本人特征已达上限（24 组），可先重新录入");
                }
                self.enrollment = Some(EnrollmentSession {
                    start: Instant::now(),
                    samples: Vec::new(),
                    staged_photo: Vec::new(),
                    append: true,
                    target_samples: (MAX_OWNER_ANCHORS - self.db.anchors.len()).min(3),
                });
                return Ok("请保持单人入镜，展示需要补充的角度或造型");
            }
            // 重新录入期间保留旧的本人特征与头像，仅当新 5 帧全部录入成功后再原子替换，
            // 避免超时或中途取消导致原有本人档案丢失。
            self.enrollment = Some(EnrollmentSession {
                start: Instant::now(),
                samples: Vec::new(),
                staged_photo: Vec::new(),
                append: false,
                target_samples: 5,
            });
            return Ok("请保持单人入镜，缓慢转头");
        }
        if action == "merge-owner" {
            self.reset();
            let mut next = self.db.clone();
            if next.anchors.is_empty() {
                return Err("请先录入本人后再合并样本");
            }
            let i = next
                .people
                .iter()
                .position(|p| p.id == id)
                .ok_or("档案已失效")?;
            if next.people[i].thumbnail.is_empty() {
                return Err("请等待该人物再次出现并核对图像后再归为本人");
            }
            if next.anchors.len() >= MAX_OWNER_ANCHORS {
                return Err("本人特征已达上限（24 组），可先重新录入");
            }
            let person = next.people.remove(i);
            if best(&next.anchors, &person.feature) < 0.92 {
                next.anchors.push(person.feature);
            }
            self.commit(next)?;
            return Ok("已归为本人档案，下次将识别为本人");
        }
        self.reset();
        let mut next = self.db.clone();
        let i = next
            .people
            .iter()
            .position(|p| p.id == id)
            .ok_or("档案已失效")?;
        let p = &mut next.people[i];
        if p.thumbnail.is_empty() {
            return Err("请等待该人物再次出现并核对图像");
        }
        let target_risk = match action {
            "danger" => Risk::Danger,
            "alert" => Risk::Alert,
            "safe" => Risk::Safe,
            _ => return Err("无效操作"),
        };
        if p.risk == target_risk {
            return Ok("");
        }
        p.risk = target_risk;
        // 保留当前会话内存中的缩略图（不写入磁盘），方便用户刚点错分级时当场改选；
        // 重启进程或关闭望风后缩略图自动清空，仍需再次入镜核对。
        self.commit(next)?;
        Ok("人物档案已更新")
    }
    fn feature(&mut self, frame: &CapturedFrame, d: &Detection) -> Option<(Vec<f32>, Vec<u8>)> {
        let image = sface::align(frame, d)?;
        let f = sface::extract(self.session.as_mut()?, &image).ok()??;
        Some((f, image))
    }
    fn register(&mut self, frame: &CapturedFrame, faces: &[Detection], now: Instant) -> String {
        let Some(enr) = self.enrollment.as_ref() else {
            return String::new();
        };
        let start = enr.start;
        let count = enr.samples.len();
        let target = enr.target_samples;
        let append = enr.append;
        if now.duration_since(start) > Duration::from_secs(15) || faces.len() > 1 {
            self.cancel();
            return "录入中止，请单人重新录入".into();
        }
        if faces.len() == 1
            && now.duration_since(start).as_millis() >= count as u128 * 450
            && faces[0].score > 0.85
            && let Some((f, image)) = self.feature(frame, &faces[0])
            && let Some(enr) = &mut self.enrollment
        {
            if !enr.samples.is_empty() && sface::dot(&enr.samples[0], &f) < 0.5 {
                self.cancel();
                return "身份不一致，请重新录入".into();
            }
            enr.samples.push(f);
            if enr.staged_photo.is_empty()
                || sface::clarity(&image) > sface::clarity(&enr.staged_photo)
            {
                enr.staged_photo = image;
            }
            if enr.samples.len() >= enr.target_samples {
                let mut next = self.db.clone();
                let captured = std::mem::take(&mut enr.samples);
                let final_photo = std::mem::take(&mut enr.staged_photo);
                if append {
                    for feat in captured {
                        if next.anchors.len() < MAX_OWNER_ANCHORS
                            && best(&next.anchors, &feat) < 0.92
                        {
                            next.anchors.push(feat);
                        }
                    }
                } else {
                    next.anchors = captured;
                    next.pool.clear();
                }
                self.cancel();
                return match self.commit(next) {
                    Ok(()) => {
                        if !final_photo.is_empty() && (!append || self.owner_thumbnail.is_empty()) {
                            self.owner_thumbnail = final_photo;
                            self.bump_archive();
                        }
                        if append {
                            "已补充本人姿态特征".into()
                        } else {
                            "本人录入成功".into()
                        }
                    }
                    Err(e) => e.to_owned(),
                };
            }
        }
        let prefix = if append { "补充姿态中" } else { "录入中" };
        format!("{prefix} {count}/{target} · 请保持单人、光线充足并缓慢转头")
    }
    // None 表示尚未建立档案，继续使用用户原有的人数与警戒区策略。
    pub fn evaluate(
        &mut self,
        frame: &CapturedFrame,
        a: &FrameAnalysis,
        archive: bool,
        now: Instant,
    ) -> Option<(bool, String)> {
        // 休眠或采集阻塞时不能把缺帧时长算成连续独处。
        if self
            .last_frame
            .is_some_and(|t| now.duration_since(t) > Duration::from_secs(2))
        {
            self.reset();
        }
        self.last_frame = Some(now);
        self.warning = false;
        self.ready = false;
        let prev_people_len = self.db.people.len();
        self.db.people.retain(|p| {
            p.risk != Risk::Pending
                || p.seen
                    .is_some_and(|seen| now.duration_since(seen) < Duration::from_secs(3600))
        });
        if self.db.people.len() != prev_people_len {
            self.bump_archive();
        }
        if self.blocked || (self.db.anchors.is_empty() && !self.enrolling()) {
            return None;
        }
        if self.session.is_none() {
            self.session = sface::load()
                .inspect_err(|e| eprintln!("SFace 加载失败 {e}"))
                .ok();
        }
        if self.session.is_none() {
            self.cancel();
            self.status = "识别加载失败 · 使用原望风规则".into();
            return None;
        }
        if self.enrolling() {
            self.status = self.register(frame, &a.detections, now);
            return None;
        }
        let mut old = std::mem::take(&mut self.tracks);
        let mut danger = false;
        let mut unknown = a.detections.len() > 6;
        let mut owner = false;
        let mut candidate = None;
        let mut approach = false;
        let mut linger = false;
        let mut near = false;
        for d in a.detections.iter().take(6) {
            let width = d.x2 - d.x1;
            let prior = old
                .iter()
                .position(|t| iou(&t.face, d) > 0.45)
                .map(|i| old.swap_remove(i));
            let mut t = prior.unwrap_or_else(|| Track {
                face: d.clone(),
                start: now,
                initial: width,
                checked: now,
                owner: false,
                identity: TrackIdentity::Unknown,
            });
            // 只在单人且位置稳定时短暂复用本人判断，新增目标必须独立识别。
            let reuse = t.owner
                && a.total_count() == 1
                && iou(&t.face, d) > 0.84
                && now.duration_since(t.checked) < Duration::from_millis(300);
            t.face = d.clone();
            if reuse {
                owner = true;
                t.identity = TrackIdentity::Owner;
            } else {
                t.checked = now;
                t.owner = false;
                t.identity = TrackIdentity::Unknown;
                if let Some((f, image)) = self.feature(frame, d) {
                    if !owner && self.db.owner(&f) {
                        owner = true;
                        t.owner = true;
                        t.identity = TrackIdentity::Owner;
                        if self.owner_thumbnail.is_empty() && d.score > 0.82 {
                            self.owner_thumbnail = image;
                            self.bump_archive();
                        }
                        if a.total_count() == 1
                            && d.score > 0.85
                            && best(&self.db.anchors, &f) >= 0.60
                        {
                            candidate = Some(f);
                        }
                    } else {
                        let (matched_id, risk, archive_changed) = self.db.classify_with_id(
                            &f,
                            image,
                            archive && d.score > 0.80,
                            now,
                        );
                        if archive_changed {
                            self.bump_archive();
                        }
                        t.identity = match matched_id {
                            Some(id) => TrackIdentity::Person { id, risk },
                            None => TrackIdentity::Unknown,
                        };
                        match risk {
                            Risk::Danger => danger = true,
                            Risk::Alert => self.warning = true,
                            Risk::Pending => unknown = true,
                            Risk::Safe => {}
                        }
                    }
                } else {
                    unknown = true;
                }
            }
            if !t.owner {
                near |= width >= 0.21;
                approach |= width > t.initial * 1.22;
                linger |= now.duration_since(t.start) >= Duration::from_secs(2);
            }
            self.tracks.push(t);
        }
        self.selected = self.selected.min(self.db.people.len().saturating_sub(1));
        self.status = if danger {
            "高危人物"
        } else if approach {
            "有人靠近"
        } else if near && unknown {
            "近处有未知人物"
        } else if linger {
            "有人停留"
        } else if unknown {
            "未知人物或画面不清"
        } else if self.warning {
            "观察中"
        } else if owner {
            "已识别本人"
        } else {
            "身份守护中"
        }
        .into();
        if owner && a.total_count() == 1 {
            let elapsed = now.duration_since(*self.alone.get_or_insert(now));
            if elapsed.as_secs() >= 60 {
                self.ready = archive && self.db.people.iter().any(|p| p.risk == Risk::Pending);
                if self.ready {
                    self.status.push_str(" · 有待标记人物")
                }
                if let Some(f) = candidate
                    && self
                        .learned
                        .is_none_or(|t| now.duration_since(t).as_secs() >= 1200)
                {
                    self.learned = Some(now);
                    let mut next = self.db.clone();
                    if next.learn(&f)
                        && let Err(e) = self.commit(next)
                    {
                        self.status = e.into();
                    }
                }
            }
        } else {
            self.alone = None;
        }
        Some((danger || unknown, self.status.clone()))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiles::Profile;
    fn synthetic() -> (CapturedFrame, FrameAnalysis) {
        let frame = CapturedFrame {
            width: 112,
            height: 112,
            rgb: (0..112 * 112 * 3).map(|i| ((i * 17) % 251) as u8).collect(),
        };
        let d = Detection {
            x1: 0.,
            y1: 0.,
            x2: 1.,
            y2: 1.,
            points: sface::TEMPLATE,
            score: 0.99,
            in_roi: true,
        };
        let analysis = FrameAnalysis {
            fresh: true,
            detections: vec![d],
            motion_ratio: 1.,
            infer_ms: 0.,
            backend_name: "ONNX人脸",
        };
        (frame, analysis)
    }
    #[test]
    fn enroll_reopen_multiface_and_clear() {
        let dir = std::env::temp_dir().join(format!("moyu-identity-test-{}", std::process::id()));
        let detector = crate::detector::CascadeDetector::new();
        assert_eq!(detector.backend_name, "ONNX人脸");
        let mut service = Identity::new(Some(dir.clone()));
        assert!(service.session.is_none());
        let (frame, mut a) = synthetic();
        service.action("enroll", 0, true).unwrap();
        let start = Instant::now();
        for i in 0..5 {
            service.evaluate(&frame, &a, false, start + Duration::from_secs(i));
        }
        assert_eq!(service.db.anchors.len(), 5);
        let mut service = Identity::new(Some(dir.clone()));
        Profiles::load(&dir.join("sface-v1.bin")).unwrap();
        assert_eq!(service.db.anchors.len(), 5);
        let now = start + Duration::from_secs(6);
        assert!(!service.evaluate(&frame, &a, false, now).unwrap().0);
        service.db.people.push(Profile {
            id: 1,
            feature: vec![0.; 128],
            risk: Risk::Pending,
            thumbnail: vec![],
            seen: Some(now),
        });
        for i in 1..60 {
            service.evaluate(&frame, &a, true, now + Duration::from_secs(i));
        }
        assert!(!service.ready);
        service.evaluate(&frame, &a, true, now + Duration::from_secs(60));
        assert!(service.ready);
        a.detections.push(a.detections[0].clone());
        assert!(
            service
                .evaluate(&frame, &a, true, now + Duration::from_secs(61))
                .unwrap()
                .0
        );
        assert!(!service.ready);
        service.action("clear", 0, false).unwrap();
        assert!(service.db.anchors.is_empty());
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn label_and_risk_policy() {
        let (frame, a) = synthetic();
        let mut db = Profiles::default();
        let mut v = vec![0.; 128];
        v[0] = 1.;
        let time = Instant::now();
        assert_eq!(db.classify(&v, vec![1], false, time), Risk::Pending);
        assert!(db.people.is_empty());
        db.classify(&v, vec![1], true, time);
        for risk in [Risk::Danger, Risk::Alert, Risk::Safe] {
            db.people[0].risk = risk;
            assert_eq!(db.classify(&v, vec![], false, time), risk);
        }
        let mut bad = a.detections[0].clone();
        bad.points = [[0.; 2]; 5];
        assert!(sface::align(&frame, &bad).is_none());
    }
    #[test]
    fn reenroll_cancel_preserves_owner_and_suspend_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("moyu-reenroll-test-{}", std::process::id()));
        let mut service = Identity::new(Some(dir.clone()));
        let (frame, a) = synthetic();
        service.action("enroll", 0, true).unwrap();
        let start = Instant::now();
        for i in 0..5 {
            service.evaluate(&frame, &a, false, start + Duration::from_secs(i));
        }
        assert_eq!(service.db.anchors.len(), 5);
        assert!(!service.owner_thumbnail.is_empty());

        // 开始重新录入后中途取消，旧的本人特征与缩略图必须完整保留。
        service.action("re-enroll", 0, true).unwrap();
        assert!(service.enrolling());
        service.cancel();
        assert_eq!(service.db.anchors.len(), 5);
        assert!(!service.owner_thumbnail.is_empty());

        // suspend(true) 连续调用不应重复递增 archive_rev。
        service.suspend(true);
        let rev_after_first = service.archive_rev();
        service.suspend(true);
        assert_eq!(service.archive_rev(), rev_after_first);

        // classify_with_id 对已归档且已有缩略图的同一人不应重复上报变更。
        let mut v = vec![0.; 128];
        v[0] = 1.;
        let mut db = Profiles::default();
        let t = Instant::now();
        let (id1, risk1, ch1) = db.classify_with_id(&v, vec![42; 16], true, t);
        assert!(id1.is_some() && risk1 == Risk::Pending && ch1);
        let (id2, risk2, ch2) = db.classify_with_id(&v, vec![42; 16], true, t);
        assert_eq!(id2, id1);
        assert_eq!(risk2, Risk::Pending);
        assert!(!ch2);

        service.action("clear", 0, false).unwrap();
        let _ = std::fs::remove_dir(dir);
    }
    #[test]
    fn merge_false_positive_into_owner_anchors() {
        let dir = std::env::temp_dir().join(format!("moyu-merge-owner-{}", std::process::id()));
        let mut service = Identity::new(Some(dir.clone()));
        let (frame, a) = synthetic();
        service.action("enroll", 0, true).unwrap();
        let start = Instant::now();
        for i in 0..5 {
            service.evaluate(&frame, &a, false, start + Duration::from_secs(i));
        }
        assert_eq!(service.db.anchors.len(), 5);

        // 模拟一个因姿态/发型变化未被识别的误触样本（与初始特征正交）
        let mut alt = vec![0.; 128];
        alt[7] = 1.;
        assert!(!service.db.owner(&alt));
        service.db.people.push(Profile {
            id: 42,
            feature: alt.clone(),
            risk: Risk::Pending,
            thumbnail: vec![1; 16],
            seen: Some(start),
        });

        // 归为本人后，特征合并入 anchors，误触人物从列表移除，且下次识别为本人。
        service.action("merge-owner", 42, false).unwrap();
        assert_eq!(service.db.anchors.len(), 6);
        assert!(service.db.people.is_empty());
        assert!(service.db.owner(&alt));

        // 持久化重载后依然能识别该新姿态为本人。
        let reloaded = Profiles::load(&dir.join("sface-v1.bin")).unwrap();
        assert_eq!(reloaded.anchors.len(), 6);
        assert!(reloaded.owner(&alt));

        service.action("clear", 0, false).unwrap();
        let _ = std::fs::remove_dir(dir);
    }
}
