//! 只保存已确认的特征。未标记陌生人、缩略图仅在当前会话的内存中保留。
use crate::sface::dot;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Risk {
    Pending,
    Danger,
    Alert,
    Safe,
}
impl Risk {
    pub fn name(self) -> &'static str {
        match self {
            Self::Pending => "待标记",
            Self::Danger => "高危",
            Self::Alert => "观察",
            Self::Safe => "安全",
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: i32,
    pub feature: Vec<f32>,
    pub risk: Risk,
    #[serde(skip)]
    pub thumbnail: Vec<u8>,
    #[serde(skip)]
    pub seen: Option<std::time::Instant>,
}
pub const MAX_OWNER_ANCHORS: usize = 24;

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Profiles {
    pub anchors: Vec<Vec<f32>>,
    pub pool: Vec<Vec<f32>>,
    pub people: Vec<Profile>,
    pub serial: i32,
}
pub fn best(features: &[Vec<f32>], f: &[f32]) -> f32 {
    features.iter().map(|v| dot(v, f)).fold(0., f32::max)
}
/// 本人特征比对三级结果，用于区分“确认本人”“姿态灰区待保持”与“非本人”。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerMatch {
    Confirmed,
    Uncertain,
    Mismatch,
}

impl Profiles {
    /// 返回 `(匹配等级, 最高相似度分数)`。
    pub fn owner_match(&self, f: &[f32]) -> (OwnerMatch, f32) {
        let anchor = best(&self.anchors, f);
        let pool = best(&self.pool, f);
        let score = anchor.max(pool);
        if anchor >= 0.46 || (anchor >= 0.40 && pool >= 0.56) {
            (OwnerMatch::Confirmed, score)
        } else if anchor >= 0.36 || pool >= 0.48 {
            (OwnerMatch::Uncertain, score)
        } else {
            (OwnerMatch::Mismatch, score)
        }
    }
    pub fn owner(&self, f: &[f32]) -> bool {
        matches!(self.owner_match(f).0, OwnerMatch::Confirmed)
    }
    pub fn learn(&mut self, f: &[f32]) -> bool {
        // 动态池不能自我扩张，每次学习必须由固定锚点背书。
        if best(&self.anchors, f) < 0.60 || best(&self.pool, f) > 0.86 {
            return false;
        }
        if self.pool.len() >= 12 {
            self.pool.remove(0);
        }
        self.pool.push(f.to_vec());
        true
    }
    #[cfg(test)]
    pub fn classify(
        &mut self,
        f: &[f32],
        image: Vec<u8>,
        archive: bool,
        now: std::time::Instant,
    ) -> Risk {
        self.classify_with_id(f, image, archive, now).1
    }
    /// 返回 `(匹配到的人物 ID, 风险分级, 档案列表或缩略图是否发生变化)`。
    pub fn classify_with_id(
        &mut self,
        f: &[f32],
        image: Vec<u8>,
        archive: bool,
        now: std::time::Instant,
    ) -> (Option<i32>, Risk, bool) {
        let mut matches = self
            .people
            .iter()
            .enumerate()
            .map(|(i, p)| (i, dot(&p.feature, f)))
            .collect::<Vec<_>>();
        matches.sort_by(|a, b| b.1.total_cmp(&a.1));
        if let Some(&(i, score)) = matches.first().filter(|v| v.1 >= 0.50) {
            let p = &mut self.people[i];

            // 放行需要更强证据。相近的两个候选人按未知处理。
            if matches.get(1).is_some_and(|v| score - v.1 < 0.06)
                || (p.risk == Risk::Safe && score < 0.60)
            {
                return (None, Risk::Pending, false);
            }
            let mut changed = false;
            if archive {
                p.seen = Some(now);
                if p.thumbnail.is_empty()
                    || (p.risk == Risk::Pending
                        && crate::sface::clarity(&image) > crate::sface::clarity(&p.thumbnail))
                {
                    p.thumbnail = image;
                    changed = true;
                }
            }
            return (Some(p.id), p.risk, changed);
        }
        if archive
            && self.people.len() < 48
            && self.serial < i32::MAX
        {
            self.serial += 1;
            let id = self.serial;
            self.people.push(Profile {
                id,
                feature: f.to_vec(),
                thumbnail: image,
                risk: Risk::Pending,
                seen: Some(now),
            });
            return (Some(id), Risk::Pending, true);
        }
        (None, Risk::Pending, false)
    }
    pub fn load(path: &Path) -> io::Result<Self> {
        let data = match fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        let bytes = lumi_core::dpapi::protect(&data, false).map_err(io::Error::other)?;
        let db: Self = serde_json::from_slice(&bytes)?;
        if db.people.len() > 48
            || db.pool.len() > 12
            || db.anchors.len() > MAX_OWNER_ANCHORS
            || db
                .anchors
                .iter()
                .chain(&db.pool)
                .chain(db.people.iter().map(|p| &p.feature))
                .any(|f| f.len() != 128 || (dot(f, f) - 1.).abs() > 0.01)
        {
            return Err(io::Error::other("档案格式无效"));
        }
        Ok(db)
    }
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let mut stored = self.clone();
        stored.people.retain(|p| p.risk != Risk::Pending);
        let data = lumi_core::dpapi::protect(&serde_json::to_vec(&stored)?, true)
            .map_err(io::Error::other)?;
        fs::create_dir_all(path.parent().ok_or_else(|| io::Error::other("缺少目录"))?)?;
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, data)?;
        fs::rename(tmp, path)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn vector(i: usize) -> Vec<f32> {
        let mut f = vec![0.; 128];
        f[i] = 1.;
        f
    }
    #[test]
    fn pool_cannot_override_anchor() {
        let mut db = Profiles {
            anchors: vec![vector(1); 5],
            pool: vec![vector(2)],
            ..Default::default()
        };
        assert!(!db.owner(&vector(2)));
        assert!(!db.learn(&vector(2)));
        assert!(db.owner(&vector(1)));
    }
    #[test]
    fn encrypted_round_trip_excludes_pending_and_images() {
        let path = std::env::temp_dir().join(format!("moyu-test-{}.bin", std::process::id()));
        let mut db = Profiles {
            anchors: vec![vector(0); 5],
            ..Default::default()
        };
        for i in [1, 1, 2] {
            db.classify(&vector(i), vec![9], true, std::time::Instant::now());
        }
        assert_eq!(db.people.len(), 2);
        db.people[0].risk = Risk::Alert;
        db.save(&path).unwrap();
        db.save(&path).unwrap();
        let loaded = Profiles::load(&path).unwrap();
        assert_eq!(loaded.people.len(), 1);
        assert!(loaded.people[0].thumbnail.is_empty());
        assert!(serde_json::from_slice::<Profiles>(&fs::read(&path).unwrap()).is_err());
        fs::remove_file(path).unwrap();
    }
}
