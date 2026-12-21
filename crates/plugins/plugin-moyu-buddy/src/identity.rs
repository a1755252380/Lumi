//! 所有识别、归档和持久化均运行在插件工作线程。
use crate::{
    camera::CapturedFrame,
    detector::{Detection, FrameAnalysis},
    profiles::{MAX_OWNER_ANCHORS, OwnerMatch, Profiles, Risk, best},
    sface::{self, ALL_POSE_BUCKETS, PoseBucket},
    tracking::{Motion, Quality},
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
    Checking,
    Person { id: i32, risk: Risk },
    Unknown,
}

/// 单人同位置本人姿态变化（侧脸/低头/模糊）宽限期：期间不立刻判未知切屏。
const OWNER_POSE_GRACE: Duration = Duration::from_millis(2200);
/// 全量多姿态录入目标样本数与超时时间。
const FULL_ENROLL_TARGET: usize = 9;
const ENROLL_TIMEOUT: Duration = Duration::from_secs(60);

struct EnrollmentSession {
    start: Instant,
    last_sample_at: Option<Instant>,
    samples: Vec<Vec<f32>>,
    covered_poses: Vec<PoseBucket>,
    staged_photo: Vec<u8>,
    sharpness: Vec<f32>,
    core_at: Option<Instant>,
    validation: Option<Validation>,
    /// true 表示在已有本人特征上追加新姿态，false 表示全量录入/重录。
    append: bool,
    target_samples: usize,
}

/// 单独用未加入模板的新帧检查动作。验证失败时不覆盖旧档案。
struct Validation {
    start: Instant,
    reference: Option<Detection>,
    step: usize,
    failures: u32,
}
impl Validation {
    const STEPS: [&'static str; 6] = [
        "正视屏幕",
        "左右转头",
        "低头",
        "左右移动身体",
        "靠近屏幕",
        "后仰回到原位",
    ];
    fn advance(&mut self, d: &Detection, matched: bool) -> bool {
        let pose = sface::estimate_pose_bucket(d);
        let width = d.x2 - d.x1;
        let reached = if let Some(base) = &self.reference {
            let w = base.x2 - base.x1;
            match self.step {
                1 => matches!(pose, PoseBucket::Left | PoseBucket::Right),
                2 => pose == PoseBucket::Down,
                3 => (base.center().0 - d.center().0).abs() > w * 0.23,
                4 => width > w * 1.12,
                _ => width < w * 1.08 && pose == PoseBucket::Center,
            }
        } else {
            pose == PoseBucket::Center
        };
        if reached {
            if matched {
                self.reference.get_or_insert_with(|| d.clone());
                self.step += 1;
            } else {
                self.failures += 1;
            }
        }
        self.step == Self::STEPS.len()
    }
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
    bodies: crate::body::BodyGuard,
    lost: Option<Track>,
    burst_until: Option<Instant>,
    pub evidence: Option<(u32, Instant)>,
    pub diagnostic: String,
    selected: usize,
    pub danger: bool,
    pub warning: bool,
    pub status: String,
    pub ready: bool,
}
struct Track {
    face: Detection,
    start: Instant,
    initial: f32,
    seen: Instant,
    motion: Motion,
    quality_since: Option<Instant>,
    last_owner_at: Option<Instant>,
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
        self.bodies = Default::default();
        self.lost = None;
        self.burst_until = None;
        self.evidence = None;
        self.diagnostic.clear();
        self.danger = false;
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
            let (done, total) = enr
                .validation
                .as_ref()
                .map_or((enr.samples.len(), enr.target_samples), |v| {
                    (v.step, Validation::STEPS.len())
                });
            let prefix = if enr.validation.is_some() {
                "动态验证"
            } else if enr.append {
                "补充姿态"
            } else {
                "录入本人"
            };
            return analysis
                .detections
                .iter()
                .take(6)
                .map(|d| LiveFaceTag {
                    x1: d.x1,
                    y1: d.y1,
                    x2: d.x2,
                    y2: d.y2,
                    label: format!("{prefix} {done}/{total} · 检测{:.0}%", d.score * 100.0),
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
                        TrackIdentity::Owner => ("本人".into(), 1),
                        TrackIdentity::Checking => ("重新核验中".into(), 2),
                        TrackIdentity::Person { id, risk } => {
                            let kind = match risk {
                                Risk::Danger => 3,
                                Risk::Alert => 2,
                                Risk::Safe => 1,
                                Risk::Pending => 3,
                            };
                            (format!("人物 #{id} {} · 检测{pct:.0}%", risk.name()), kind)
                        }
                        TrackIdentity::Unknown => (format!("未知人物 · 检测{pct:.0}%"), 3),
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
                    (format!("警戒区目标 · 检测{pct:.0}%"), 3)
                } else {
                    (format!("人脸 · 检测{pct:.0}%"), 0)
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
    /// 未匹配人脸的人体才额外画框，沿用预览的观察和告警样式。
    pub fn body_tags(&self, now: Instant) -> impl Iterator<Item = LiveFaceTag> + '_ {
        let following = self.bodies.following(now);
        self.bodies.unmatched().map(move |b| LiveFaceTag {
            x1: b.x1,
            y1: b.y1,
            x2: b.x2,
            y2: b.y2,
            label: if following {
                "人体跟踪 · 待核验"
            } else {
                "人体 · 未见人脸"
            }
            .into(),
            kind: if following { 2 } else { 3 },
        })
    }
    pub fn burst(&self, now: Instant) -> bool {
        self.enrolling() || self.burst_until.is_some_and(|until| now < until)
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
                    last_sample_at: None,
                    samples: Vec::new(),
                    covered_poses: Vec::new(),
                    staged_photo: Vec::new(),
                    sharpness: vec![],
                    core_at: None,
                    validation: None,
                    append: true,
                    target_samples: (MAX_OWNER_ANCHORS - self.db.anchors.len()).min(5),
                });
                return Ok("请保持单人入镜，缓慢展示需要补充的角度或造型");
            }
            // 重新录入期间保留旧的本人特征与头像，仅当新多姿态样本录入成功后再原子替换，
            // 避免超时或中途取消导致原有本人档案丢失。
            self.enrollment = Some(EnrollmentSession {
                start: Instant::now(),
                last_sample_at: None,
                samples: Vec::new(),
                covered_poses: Vec::new(),
                staged_photo: Vec::new(),
                sharpness: vec![],
                core_at: None,
                validation: None,
                append: false,
                target_samples: FULL_ENROLL_TARGET,
            });
            return Ok("请保持单人入镜，像录 Face ID 一样缓慢转头一周");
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
    // 严格对齐优先，宽松结果仅用于实时比对，不能学习或创建档案。
    fn verify(
        &mut self,
        frame: &CapturedFrame,
        d: &Detection,
    ) -> Option<(Vec<f32>, Vec<u8>, Quality)> {
        let strict = sface::align(frame, d);
        let ok = strict.is_some();
        let image = strict.or_else(|| sface::align_for_verify(frame, d))?;
        let q = Quality::assess(d, &image, ok);
        let f = sface::extract(self.session.as_mut()?, &image).ok()??;
        Some((f, image, q))
    }
    fn commit_enrollment(
        &mut self,
        append: bool,
        captured: Vec<Vec<f32>>,
        final_photo: Vec<u8>,
    ) -> String {
        let mut next = self.db.clone();
        if append {
            for feat in captured {
                if next.anchors.len() < MAX_OWNER_ANCHORS && best(&next.anchors, &feat) < 0.92 {
                    next.anchors.push(feat);
                }
            }
        } else {
            next.anchors = captured;
            next.pool.clear();
        }
        self.cancel();
        match self.commit(next) {
            Ok(()) => {
                if !final_photo.is_empty() && (!append || self.owner_thumbnail.is_empty()) {
                    self.owner_thumbnail = final_photo;
                    self.bump_archive();
                }
                if append {
                    "已补充本人多姿态特征".into()
                } else {
                    "本人多姿态录入成功".into()
                }
            }
            Err(e) => e.to_owned(),
        }
    }
    fn register(&mut self, frame: &CapturedFrame, faces: &[Detection], now: Instant) -> String {
        let Some(enr) = self.enrollment.as_ref() else {
            return String::new();
        };
        let start = enr.start;
        let last_sample_at = enr.last_sample_at;
        let count = enr.samples.len();
        let target = enr.target_samples;
        let append = enr.append;
        if faces.len() > 1 {
            self.cancel();
            return "检测到多人，录入已中止，请单人重新录入".into();
        }
        let elapsed = now.saturating_duration_since(start);
        let gap = last_sample_at
            .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(220));
        if let Some(v) = &enr.validation {
            if now.duration_since(v.start) > Duration::from_secs(45) {
                let step = Validation::STEPS[v.step];
                self.cancel();
                return format!("验证超时 · 请重新录入并补强「{step}」");
            }
            if gap
                && let [d] = faces
                && let Some((f, _, q)) = self.verify(frame, d)
                && q != Quality::Low
                && let Some(e) = self.enrollment.as_mut()
                && let Some(v) = e.validation.as_mut()
            {
                e.last_sample_at = Some(now);
                if v.advance(d, best(&e.samples, &f) >= 0.46) {
                    return self.finish_enrollment();
                }
            }
            return self.validation_hint();
        }
        if append && elapsed > Duration::from_secs(20) && count > 0 {
            return self.finish_enrollment();
        }
        if !append
            && enr
                .core_at
                .is_some_and(|at| now.duration_since(at) >= Duration::from_secs(6))
        {
            return self.begin_validation(now);
        }
        if (elapsed > ENROLL_TIMEOUT && enr.core_at.is_none())
            || (append && elapsed > Duration::from_secs(20))
        {
            self.cancel();
            return "录入超时 · 请确保正脸、左右、抬头和低头均清晰可见".into();
        }
        if gap
            && let [d] = faces
            && d.score > 0.78
            && let Some((f, image)) = self.feature(frame, d)
            && Quality::assess(d, &image, true) == Quality::High
            && let Some(e) = self.enrollment.as_mut()
        {
            let pose = sface::estimate_pose_bucket(d);
            if !append && e.samples.is_empty() && pose != PoseBucket::Center {
                return "录入 0/9 · 请先正视屏幕".into();
            }
            let similar = best(&e.samples, &f);
            if (!e.samples.is_empty() && similar < 0.40)
                || (append && best(&self.db.anchors, &f) < 0.40)
            {
                return "与本人特征差异较大 · 请回到正脸后缓慢转动".into();
            }
            let sharp = sface::clarity(&image);
            let previous = e.covered_poses.iter().position(|p| *p == pose);
            if let Some(i) = previous.filter(|_| !append) {
                if sharp > e.sharpness[i] && similar >= 0.55 {
                    e.samples[i] = f;
                    e.sharpness[i] = sharp;
                }
            } else if !append || (similar < 0.90 && best(&self.db.anchors, &f) < 0.92) {
                e.samples.push(f);
                e.covered_poses.push(pose);
                e.sharpness.push(sharp);
            }
            e.last_sample_at = Some(now);
            if e.staged_photo.is_empty()
                || (pose == PoseBucket::Center && sharp > sface::clarity(&e.staged_photo))
            {
                e.staged_photo = image;
            }
            if e.samples.len() >= target {
                if append {
                    return self.finish_enrollment();
                }
                return self.begin_validation(now);
            }
            if ALL_POSE_BUCKETS[..5]
                .iter()
                .all(|p| e.covered_poses.contains(p))
            {
                e.core_at.get_or_insert(now);
            }
        }
        let Some(e) = &self.enrollment else {
            return String::new();
        };
        if append {
            return format!("补充姿态 {}/{target} · 展示不同角度或造型", e.samples.len());
        }
        let next = ALL_POSE_BUCKETS
            .iter()
            .find(|p| !e.covered_poses.contains(p))
            .map(|p| p.label())
            .unwrap_or("");
        let hint = if e.core_at.is_some() { "可选" } else { "请" };
        format!("录入 {}/{target} · {hint}{next}", e.samples.len())
    }
    fn begin_validation(&mut self, now: Instant) -> String {
        if let Some(e) = &mut self.enrollment {
            e.validation = Some(Validation {
                start: now,
                reference: None,
                step: 0,
                failures: 0,
            });
            e.last_sample_at = Some(now);
        }
        self.validation_hint()
    }
    fn validation_hint(&self) -> String {
        let Some(v) = self.enrollment.as_ref().and_then(|e| e.validation.as_ref()) else {
            return String::new();
        };
        format!(
            "动态验证 {}/6 · {} · 未匹配 {} 次",
            v.step + 1,
            Validation::STEPS[v.step],
            v.failures
        )
    }
    fn finish_enrollment(&mut self) -> String {
        let Some(e) = self.enrollment.take() else {
            return String::new();
        };
        self.commit_enrollment(e.append, e.samples, e.staged_photo)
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
        self.danger = false;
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
        self.evidence = None;
        self.diagnostic.clear();
        self.bodies.update(frame, &a.detections, now);
        let body_evidence = self.bodies.evidence();
        let following = self.bodies.following(now);
        if self.bodies.unavailable {
            self.diagnostic = "人体检测不可用 · 仅人脸守护".into();
        }
        let mut old = std::mem::take(&mut self.tracks);
        // 漏检只保留最后一条单人本人候选。空画面不能累计独处或用于自动恢复。
        if a.detections.is_empty() {
            if old.len() == 1 && old[0].last_owner_at.is_some() {
                self.lost = old.pop();
                self.burst_until = Some(now + Duration::from_millis(800));
            }
            self.lost = self
                .lost
                .take()
                .filter(|t| now.duration_since(t.seen) <= Duration::from_millis(1500));
            if let Some(track) = &mut self.lost {
                self.bodies.project(&mut track.face, now);
            }
            self.status = if let Some((hits, since, approach)) = body_evidence {
                self.lost = None;
                self.evidence = Some((hits, since));
                if approach {
                    "有人靠近 · 未见人脸"
                } else {
                    "检测到未核验人体"
                }
            } else if following {
                "人体跟踪中 · 等待人脸核验"
            } else if self.lost.is_some() {
                "暂时丢失 · 等待重新核验"
            } else {
                "身份守护中"
            }
            .into();
            self.alone = None;
            return Some((body_evidence.is_some(), self.status.clone()));
        }
        let recovering = self.lost.is_some();
        if a.total_count() == 1 {
            old.extend(self.lost.take());
        } else {
            self.lost = None;
        }
        let mut danger_evidence = None;
        let mut danger = false;
        let mut unknown = a.detections.len() > 6 || body_evidence.is_some();
        let mut normal_evidence = body_evidence.map(|(hits, at, _)| (hits, at));
        let mut owner = false;
        let mut owner_grace_active = false;
        let mut candidate = None;
        let mut approach = false;
        let mut linger = false;
        let mut near = false;
        let solo_frame = a.total_count() == 1 && self.bodies.unmatched().next().is_none();
        for (index, d) in a.detections.iter().take(6).enumerate() {
            let width = d.x2 - d.x1;
            let prior = old
                .iter()
                .enumerate()
                .filter_map(|(i, t)| {
                    t.motion
                        .cost(&t.face, d, now.duration_since(t.seen))
                        .map(|c| (i, c))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| old.swap_remove(i));
            let linked = prior.is_some();
            let mut t = prior.unwrap_or_else(|| Track {
                face: d.clone(),
                start: now,
                initial: width,
                seen: now,
                motion: Motion::default(),
                quality_since: None,
                last_owner_at: None,
                owner: false,
                identity: TrackIdentity::Unknown,
            });
            let gap = now.duration_since(t.seen);
            let fast = linked && t.motion.observe(&t.face, d, gap);
            if fast || recovering || !linked {
                self.burst_until = Some(now + Duration::from_millis(800));
            }
            if !solo_frame || (recovering && gap > Duration::from_millis(800)) {
                t.last_owner_at = None;
            }
            t.seen = now;
            t.face = d.clone();
            let t_previous_identity = t.identity;
            t.owner = false;
            t.identity = TrackIdentity::Unknown;
            let can_hold = solo_frame
                && t.last_owner_at
                    .is_some_and(|at| now.duration_since(at) <= OWNER_POSE_GRACE);
            let mut pending = false;
            let mut dangerous = false;
            let mut checking = can_hold;
            let prior_quality = t.quality_since.take();
            if let Some((f, image, q)) = self.verify(frame, d) {
                let (matched, score) = self.db.owner_match(&f);
                let held = t.motion.hold(now, matched, q);
                if self.diagnostic.is_empty() {
                    let state = if !linked {
                        "新轨迹"
                    } else if recovering {
                        "找回"
                    } else if fast {
                        "移动"
                    } else {
                        "连续"
                    };
                    self.diagnostic = format!("{state} · 质量{} · 相似度{score:.2}", q.label());
                }
                let high = q == Quality::High;
                if !owner && matched == OwnerMatch::Confirmed && q != Quality::Low {
                    owner = true;
                    t.owner = true;
                    t.identity = TrackIdentity::Owner;
                    t.last_owner_at = Some(now);
                    self.bodies.confirm(index, now);
                    checking = false;
                    if high && self.owner_thumbnail.is_empty() && d.score > 0.82 {
                        self.owner_thumbnail = image;
                        self.bump_archive();
                    }
                    if high
                        && solo_frame
                        && !fast
                        && !recovering
                        && d.score > 0.85
                        && best(&self.db.anchors, &f) >= 0.60
                    {
                        candidate = Some(f);
                    }
                } else {
                    // 高危匹配优先于姿态宽限。建档另需同轨迹持续、稳定的高清证据。
                    checking &= held;
                    let stable =
                        archive && high && !fast && !recovering && d.score > 0.80 && !checking;
                    // 归档质量单独累计，避免低清帧凑数，也允许安全人物重新入镜后更新缩略图。
                    t.quality_since = stable.then_some(prior_quality.unwrap_or(now));
                    let write = t
                        .quality_since
                        .is_some_and(|at| now.duration_since(at) >= Duration::from_millis(250));
                    let (id, risk, changed) = self.db.classify_with_id(&f, image, write, now);
                    if changed {
                        self.bump_archive();
                    }
                    if risk == Risk::Danger || !checking {
                        checking = false;
                        if let Some(id) = id
                            && (high || risk == Risk::Danger)
                        {
                            t.identity = TrackIdentity::Person { id, risk };
                        }
                        match risk {
                            Risk::Danger => {
                                danger = true;
                                dangerous = true;
                            }
                            Risk::Alert if high => self.warning = true,
                            Risk::Safe if high => {}
                            _ => pending = true,
                        }
                    }
                }
            } else {
                pending = !checking;
                if self.diagnostic.is_empty() {
                    self.diagnostic = "对齐失败 · 质量低".into();
                }
            }
            if checking {
                self.burst_until = Some(now + Duration::from_millis(800));
                owner_grace_active = true;
                t.identity = TrackIdentity::Checking;
            } else if !t.owner {
                self.bodies.reject(index);
                t.last_owner_at = None;
            }
            unknown |= pending;
            // 仅同一轨迹、同一风险级别连续命中才可触发，切换目标不能借用前一人的时间。
            if dangerous
                != matches!(
                    t_previous_identity,
                    TrackIdentity::Person {
                        risk: Risk::Danger,
                        ..
                    }
                )
            {
                t.motion.evidence(now, false);
            }
            t.motion.evidence(now, pending || dangerous);
            if let Some(at) = t.motion.since {
                let entry = if dangerous {
                    &mut danger_evidence
                } else {
                    &mut normal_evidence
                };
                if entry.is_none_or(|(_, since)| at < since) {
                    *entry = Some((t.motion.hits, at));
                }
            }
            if !t.owner && !checking {
                near |= width >= 0.21;
                approach |= width > t.initial * 1.22;
                linger |= now.duration_since(t.start) >= Duration::from_secs(2);
            }
            self.tracks.push(t);
        }
        self.evidence = danger_evidence.or(normal_evidence);
        self.danger = danger;
        self.selected = self.selected.min(self.db.people.len().saturating_sub(1));
        self.status = if danger {
            "高危人物"
        } else if let Some((_, _, growing)) = body_evidence {
            if growing {
                "有人靠近 · 未见人脸"
            } else {
                "发现额外人体 · 未见人脸"
            }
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
        } else if owner_grace_active {
            "姿态变化 · 重新核验中"
        } else if owner {
            "已识别本人"
        } else {
            "身份守护中"
        }
        .into();
        if owner && solo_frame {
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
    fn enroll_five_synthetic(
        service: &mut Identity,
        frame: &CapturedFrame,
        a: &FrameAnalysis,
        start: Instant,
    ) {
        service.action("enroll", 0, true).unwrap();
        let mut a_pose = a.clone();
        // 先跑 1 帧真实提取，确认首帧入库与去重逻辑正常工作。
        service.evaluate(frame, &a_pose, false, start);
        if let Some(enr) = service.enrollment.as_mut() {
            assert_eq!(enr.samples.len(), 1);
            // 同一正脸重复帧应被角度去重过滤，避免 9 槽位全挤成正脸。
            let base = enr.samples[0].clone();
            service.evaluate(frame, &a_pose, false, start + Duration::from_secs(1));
            assert_eq!(service.enrollment.as_ref().unwrap().samples.len(), 1);
            // 补齐核心方向，进入独立验证阶段。
            let enr = service.enrollment.as_mut().unwrap();
            for i in 1..5 {
                let mut v = base.clone();
                v[i] = (v[i] + 0.5).clamp(-1.0, 1.0);
                let norm = sface::dot(&v, &v).sqrt();
                for x in &mut v {
                    *x /= norm;
                }
                enr.samples.push(v);
                enr.sharpness.push(1.);
                enr.covered_poses.push(ALL_POSE_BUCKETS[i]);
            }
        }
        a_pose.detections[0].score = 0.99;
        for sec in 2..=9 {
            service.evaluate(frame, &a_pose, false, start + Duration::from_secs(sec));
        }
        assert!(service.enrollment.as_ref().unwrap().validation.is_some());
        // 合成图像不模拟真实转头纹理，单独验证动作顺序，最后一步重新运行模型。
        let v = service
            .enrollment
            .as_mut()
            .unwrap()
            .validation
            .as_mut()
            .unwrap();
        let mut d = a.detections[0].clone();
        assert!(!v.advance(&d, true));
        d.points[2][0] += 10.;
        assert!(!v.advance(&d, true));
        d.points = sface::TEMPLATE;
        d.points[2][1] += 10.;
        assert!(!v.advance(&d, true));
        d.x1 += 0.5;
        assert!(!v.advance(&d, true));
        d.x1 = -0.2;
        assert!(!v.advance(&d, true));
        service.evaluate(frame, a, false, start + Duration::from_secs(10));
        assert!(!service.enrolling());
        assert_eq!(service.db.anchors.len(), 5);
    }
    #[test]
    fn enroll_reopen_multiface_and_clear() {
        let dir = std::env::temp_dir().join(format!("moyu-identity-test-{}", std::process::id()));
        let detector = crate::detector::CascadeDetector::new();
        assert_eq!(detector.backend_name, "ONNX人脸");
        let mut service = Identity::new(Some(dir.clone()));
        assert!(service.session.is_none());
        let (frame, mut a) = synthetic();
        let start = Instant::now();
        enroll_five_synthetic(&mut service, &frame, &a, start);
        assert_eq!(service.db.anchors.len(), 5);
        let mut service = Identity::new(Some(dir.clone()));
        Profiles::load(&dir.join("sface-v1.bin")).unwrap();
        assert_eq!(service.db.anchors.len(), 5);
        let now = start + Duration::from_secs(22);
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
    fn owner_pose_grace_and_multiface_bypass() {
        let dir = std::env::temp_dir().join(format!("moyu-pose-grace-{}", std::process::id()));
        let mut service = Identity::new(Some(dir.clone()));
        let (frame, a) = synthetic();
        let start = Instant::now();
        enroll_five_synthetic(&mut service, &frame, &a, start);

        let t0 = start + Duration::from_secs(22);
        assert!(!service.evaluate(&frame, &a, false, t0).unwrap().0);

        // 单人同位置对齐失败（例如低头/大侧脸/边缘），2.2s 宽限期内应保持本人不误触。
        let mut degraded = a.clone();
        degraded.detections[0].score = 0.50;
        let t1 = t0 + Duration::from_millis(800);
        assert!(!service.evaluate(&frame, &degraded, false, t1).unwrap().0);
        assert!(service.status.contains("重新核验"));

        // 保持连续出帧直到超过 2.2s 宽限期，仍无法核验时应恢复正常报警避免长期漏检。
        let t1b = t0 + Duration::from_millis(1800);
        assert!(!service.evaluate(&frame, &degraded, false, t1b).unwrap().0);
        let t2 = t0 + Duration::from_millis(2500);
        assert!(service.evaluate(&frame, &degraded, false, t2).unwrap().0);

        // 重新确认本人后，一旦画面出现第 2 人，即使在宽限期内也必须立即取消宽限并报警。
        let t3 = t2 + Duration::from_millis(100);
        assert!(!service.evaluate(&frame, &a, false, t3).unwrap().0);
        let mut two = degraded.clone();
        two.detections.push(degraded.detections[0].clone());
        let t4 = t3 + Duration::from_millis(200);
        assert!(service.evaluate(&frame, &two, false, t4).unwrap().0);

        service.action("clear", 0, false).unwrap();
        let _ = std::fs::remove_dir(dir);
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
        let start = Instant::now();
        enroll_five_synthetic(&mut service, &frame, &a, start);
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
        let start = Instant::now();
        enroll_five_synthetic(&mut service, &frame, &a, start);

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

    #[test]
    fn lost_face_is_not_confirmation_and_replacement_is_not_owner() {
        let (frame, mut a) = synthetic();
        let mut service = Identity {
            session: Some(sface::load().unwrap()),
            ..Default::default()
        };
        let (f, _) = service.feature(&frame, &a.detections[0]).unwrap();
        service.db.anchors.push(f.clone());
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        assert!(!service.evaluate(&frame, &a, true, t).unwrap().0);
        let mut empty = a.clone();
        empty.detections.clear();
        service.evaluate(&frame, &empty, true, at(100));
        assert!(service.burst(at(120)) && !service.alone_confirmed());
        assert!(service.live_tags(&empty, true).is_empty());
        a.detections[0].score = 0.5;
        assert!(!service.evaluate(&frame, &a, true, at(180)).unwrap().0);
        assert!(!service.alone_confirmed() && service.db.people.is_empty());
        a.detections[0].score = 0.99;
        assert!(!service.evaluate(&frame, &a, true, at(250)).unwrap().0);
        assert!(service.alone_confirmed());
        // 同位置下模拟完全不匹配的身份特征，确认不会复用上一帧的放行。
        service.db.anchors = vec![f.iter().map(|x| -x).collect()];
        assert!(service.evaluate(&frame, &a, true, at(300)).unwrap().0);
        assert!(!service.alone_confirmed() && service.db.people.is_empty());
        service.db.people.push(Profile {
            id: 5,
            feature: f,
            risk: Risk::Danger,
            thumbnail: vec![],
            seen: None,
        });
        assert!(service.evaluate(&frame, &a, true, at(360)).unwrap().0);
        assert!(service.danger);
        assert_eq!(service.evidence, Some((1, at(360))));
    }
    #[test]
    fn incomplete_enrollment_preserves_old_profile() {
        let (frame, a) = synthetic();
        let mut service = Identity {
            path: Some(std::env::temp_dir().join("moyu-incomplete-test")),
            ..Default::default()
        };
        service.db.anchors.push(vec![1.; 128]);
        service.action("re-enroll", 0, true).unwrap();
        let start = service.enrollment.as_ref().unwrap().start;
        service.register(&frame, &a.detections, start + Duration::from_secs(61));
        assert!(!service.enrolling());
        assert_eq!(service.db.anchors, vec![vec![1.; 128]]);
    }
}
