//! 在已遮盖的问答上固定采样位置。排除、编辑都不能悄悄替换用户已核对的材料。
use super::*;
use lumi_core::chat_context::estimate_cost;
use std::collections::HashSet;
const SCENES: [&str; 8] = [
    "日常",
    "玩笑",
    "关心",
    "冲突与和解",
    "情感",
    "经历",
    "其他",
    "称呼",
];
const PAGE: usize = 6;
fn scene(turn: &Turn) -> usize {
    let text = format!("{} {}", turn.0, turn.1.join(" "));
    for (i, words) in [
        (3, &["生气", "对不起", "道歉", "吵架", "原谅", "抱歉"][..]),
        (
            2,
            &[
                "难过",
                "不舒服",
                "累了",
                "好累",
                "没事吧",
                "别怕",
                "别急",
                "辛苦",
                "生病",
            ],
        ),
        (4, &["想你", "喜欢", "爱你", "想家", "抱抱"]),
        (5, &["面试", "毕业", "恭喜", "考试", "生日", "搬家", "入职"]),
        (1, &["哈哈", "笑死", "开玩笑", "嘿嘿"]),
        (7, &["宝贝", "亲爱", "老哥", "姐姐", "哥哥", "小朋友"]),
        (0, &["早安", "晚安", "吃饭", "好呀", "好的", "嗯", "收到"]),
    ] {
        if words.iter().any(|w| text.contains(w)) {
            return i;
        }
    }
    6
}
// 预览与实际请求共用统计过程，界面不解析面向模型的统计文本。
pub(crate) type Metrics = Vec<(&'static str, String)>;

#[derive(Default)]
pub(crate) struct Review {
    rows: Vec<Turn>,
    groups: Vec<usize>,
    sessions: Vec<usize>,
    roles: Vec<usize>,
    excluded: HashSet<usize>,
    mode: usize,
    filter: usize,
    page: usize,
    view: Vec<usize>,
    editing: Option<usize>,
    summary: String,
    usage: Metrics,
    speech: Metrics,
    counts: [i32; 3],
    invalid_reason: String,
    query: String,
    valid: bool,
    extra: HashSet<usize>,
    differences: HashSet<usize>,
}
pub(crate) struct Screen {
    pub summary: String,
    pub usage: Metrics,
    pub speech: Metrics,
    pub counts: [i32; 3],
    pub invalid_reason: String,
    pub matches: i32,
    pub query: String,
    pub lines: Vec<(String, String)>,
    pub page: i32,
    pub pages: i32,
    pub filter: i32,
    pub mode: i32,
    pub valid: bool,
    pub edit: Option<String>,
    pub excluded: i32,
}
fn format_turn((q, a): &Turn) -> String {
    let mut text = String::new();
    if !q.is_empty() {
        text.push_str(&format!("上下文：{q}\n"))
    }
    for line in a {
        text.push_str(&format!("目标：{line}\n"))
    }
    text
}
// 只统计将发给服务的文字，验证答案仅在本地核对。
fn matches_mask(row: &Turn, role: usize, category: usize) -> bool {
    let hit = |text: &str| match category {
        6 => text.contains("[地址已遮盖]") || text.contains("[已遮盖]") || text.contains("[昵称]"),
        7 => text.contains("[地址已遮盖]"),
        8 => text.contains("[已遮盖]"),
        9 => text.contains("[昵称]"),
        _ => false,
    };
    hit(&row.0) || (role == 1 && row.1.iter().any(|line| hit(line)))
}

impl Review {
    pub fn new(sample: &str) -> Self {
        let mut sessions = Vec::new();
        let mut rows = Vec::new();
        for (session, section) in sample.split("\n\n").enumerate() {
            rows.extend(turns(section));
            sessions.resize(rows.len(), session);
        }
        let groups = rows
            .iter()
            .enumerate()
            .map(|(i, r)| scene(r) * 3 + i * 3 / rows.len())
            .collect();
        let mut review = Self {
            rows,
            sessions,
            groups,
            mode: 1,
            ..Default::default()
        };
        review.select();
        review
    }
    fn select(&mut self) {
        let n = self.rows.len();
        let mut bins = vec![Vec::new(); 24];
        let mut seen = HashSet::new();
        for (i, row) in self.rows.iter().enumerate() {
            if seen.insert(row) {
                bins[self.groups[i]].push(i)
            }
        }
        // 每个场景、时期轮流取样，按稳定顺序散开，避免总取各时期的第一天。
        for bin in &mut bins {
            bin.sort_by_key(|&i| (i as u64).wrapping_mul(11400714819323198485));
        }
        self.roles = vec![3; n];
        let mut held = HashSet::new();
        let mut probes = 0;
        let limit = (seen.len() / 5).min(if self.mode == 0 { 8 } else { 32 });
        for bin in &bins {
            if bin.len() < 2 {
                continue;
            }
            if let Some(&i) = bin.last() {
                let r = &self.rows[i];
                if probes < limit && !r.0.is_empty() && format_turn(r).len() <= 1500 {
                    self.roles[i] = 2;
                    held.insert(r);
                    probes += 1;
                }
            }
        }
        // 稀疏场景优先保留提取证据，其余盲测配额由样本丰富的场景补足。
        for bin in &bins {
            for &i in bin.iter().skip(1).rev() {
                if probes >= limit {
                    break;
                }
                let r = &self.rows[i];
                if self.roles[i] != 2 && !r.0.is_empty() && format_turn(r).len() <= 1500 {
                    self.roles[i] = 2;
                    held.insert(r);
                    probes += 1;
                }
            }
        }
        for (i, row) in self.rows.iter().enumerate() {
            if held.contains(row) && self.roles[i] != 2 {
                self.roles[i] = 4
            }
        }
        if self.mode == 2 {
            for role in &mut self.roles {
                if *role == 3 {
                    *role = 1
                }
            }
        } else {
            let mut budget = if self.mode == 0 { 14500 } else { 82000 };
            let mut queues = bins.into_iter().map(|v| v.into_iter()).collect::<Vec<_>>();
            loop {
                let mut advanced = false;
                for queue in &mut queues {
                    if let Some(i) = queue.next() {
                        advanced = true;
                        if self.roles[i] != 3 {
                            continue;
                        }
                        let cost = estimate_cost(&format_turn(&self.rows[i]))
                            + 16
                            + self.rows[i].1.len() * 12;
                        if cost <= budget {
                            self.roles[i] = 1;
                            budget -= cost;
                        }
                    }
                }
                if !advanced {
                    break;
                }
            }
            if !self.roles.contains(&1)
                && let Some(i) = self.roles.iter().position(|&v| v == 3)
            {
                self.roles[i] = 1;
            }
        }
        self.refresh();
    }
    fn indices(&self, role: usize) -> impl Iterator<Item = usize> + '_ {
        (0..self.rows.len()).filter(move |i| self.roles[*i] == role && !self.excluded.contains(i))
    }
    pub fn partition(&self) -> Partition {
        self.partition_with_metrics().0
    }
    fn partition_with_metrics(&self) -> (Partition, Metrics) {
        let training = self
            .indices(1)
            .map(|i| self.rows[i].clone())
            .collect::<Vec<_>>();
        let probes = self.indices(2).map(|i| self.rows[i].clone()).collect();
        let mut common = BTreeMap::new();
        let mut stops = 0;
        let mut count = 0;
        let mut chars = 0;
        let mut short = 0;
        let mut questions = 0;
        let mut bursts = 0;
        for i in self.indices(1).chain(self.indices(3)) {
            let a = &self.rows[i].1;
            bursts += usize::from(a.len() > 1);
            for s in a {
                for word in [
                    "哈哈", "嗯嗯", "好呀", "好吧", "没事", "别急", "辛苦", "晚安", "收到", "加油",
                    "真的", "可以", "记得",
                ] {
                    if s.contains(word) {
                        *common.entry(word).or_insert(0usize) += 1;
                    }
                }
                stops += usize::from(s.ends_with(['。', '！', '？', '!', '?', '.']));
                count += 1;
                let len = s.chars().count();
                chars += len;
                short += usize::from(len <= 10);
                questions += usize::from(s.contains(['?', '？']));
            }
        }
        let mut common = common.into_iter().collect::<Vec<_>>();
        common.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let phrases = common
            .iter()
            .take(4)
            .map(|(word, n)| format!("{word}×{n}"))
            .collect::<Vec<_>>()
            .join("、");
        let phrases = if phrases.is_empty() {
            "未识别"
        } else {
            &phrases
        };
        let stats = format!(
            "{} 条发言，平均 {:.1} 字，短句（≤10 字）{} 条，带问号 {} 条，多条连发 {} 轮，句末标点 {stops} 条，常用表达 {phrases}",
            count,
            chars as f64 / count.max(1) as f64,
            short,
            questions,
            bursts
        );
        let speech = vec![
            ("发言", format!("{count} 条")),
            (
                "平均长度",
                format!("{:.1} 字", chars as f64 / count.max(1) as f64),
            ),
            ("短句（≤10 字）", format!("{short} 条")),
            ("带问号", format!("{questions} 条")),
            ("连续发送", format!("{bursts} 轮")),
            ("句末标点", format!("{stops} 条")),
            ("常用表达", phrases.to_string()),
        ];
        (
            Partition {
                training,
                probes,
                starts: {
                    let mut previous = None;
                    self.indices(1)
                        .enumerate()
                        .filter_map(|(j, i)| {
                            (previous.replace(self.sessions[i]) != Some(self.sessions[i]))
                                .then_some(j)
                        })
                        .collect()
                },
                differences: Vec::new(),
                evidence: Vec::new(),
                stats,
            },
            speech,
        )
    }
    fn refresh(&mut self) {
        let (part, speech) = self.partition_with_metrics();
        self.speech = speech;
        let categories = self
            .indices(1)
            .map(|i| self.groups[i] / 3)
            .collect::<HashSet<_>>()
            .len();
        let periods = self
            .indices(1)
            .map(|i| self.groups[i] % 3)
            .collect::<HashSet<_>>()
            .len();
        let plan = batches::Plan::new(&part);
        self.valid = plan.is_ok();
        self.usage = vec![
            ("场景覆盖", format!("{categories} / 8 类")),
            ("时期覆盖", format!("{periods} / 3 段")),
            ("仅统计", format!("{} 组", self.indices(3).count())),
            ("隔离重复问题", format!("{} 组", self.indices(4).count())),
        ];
        if let Ok(plan) = &plan {
            self.usage.extend([
                ("提取输入", format!("约 {} Token", plan.tokens)),
                ("提取批次", format!("{} 批", plan.batches.len())),
                (
                    "分析请求",
                    format!("约 {} 次", plan.calls(part.probes.len())),
                ),
                ("生成台词", "另 4 次".into()),
            ]);
        }
        let estimate = match plan {
            Ok(plan) => format!(
                "提取 {} 批，约 {} Token，含合并、综合、盲测共约 {} 次请求。台词另需 4 次，重试另计。",
                plan.batches.len(),
                plan.tokens,
                plan.calls(part.probes.len())
            ),
            Err(e) => e,
        };
        let masked = self
            .indices(1)
            .chain(self.indices(2))
            .filter(|&i| matches_mask(&self.rows[i], self.roles[i], 6))
            .count();
        // 概览与发送计划共用同一份分区，遮盖数只计算待发内容。
        self.counts = [
            part.training.len() as i32,
            part.probes.len() as i32,
            masked as i32,
        ];
        self.invalid_reason = if self.valid {
            String::new()
        } else {
            estimate.clone()
        };
        self.summary = format!(
            "提取 {} 组 · 盲测 {} 组 · 仅统计 {} 组 · 已排除 {} 组 · 隔离重复盲测 {} 组\n覆盖 {categories}/8 类场景、{periods}/3 个时期。{}。\n{estimate}",
            part.training.len(),
            part.probes.len(),
            self.indices(3).count(),
            self.excluded.len(),
            self.indices(4).count(),
            part.stats
        );
        self.list();
    }
    fn list(&mut self) {
        self.view = (0..self.rows.len())
            .filter(|i| {
                if self.excluded.contains(i) {
                    self.filter == 4
                } else {
                    match self.filter {
                        0 => self.roles[*i] <= 2,
                        1..=3 => self.roles[*i] == self.filter,
                        5 => self.extra.contains(i),
                        6..=9 => {
                            self.roles[*i] <= 2
                                && matches_mask(&self.rows[*i], self.roles[*i], self.filter)
                        }
                        _ => false,
                    }
                }
            })
            .filter(|&i| {
                self.query.is_empty()
                    || self.rows[i].0.contains(&self.query)
                    || self.rows[i].1.iter().any(|line| line.contains(&self.query))
            })
            .collect();
        self.page = self.page.min(self.view.len().saturating_sub(1) / PAGE);
    }
    pub fn differences(&mut self, indices: &[usize]) {
        self.differences = self
            .indices(2)
            .enumerate()
            .filter(|(j, _)| indices.contains(j))
            .map(|(_, i)| self.groups[i] / 3)
            .collect();
    }
    pub fn can_supplement(&self) -> bool {
        let known: HashSet<_> = self.indices(1).map(|i| &self.rows[i]).collect();
        self.indices(3).any(|i| {
            self.differences.contains(&(self.groups[i] / 3)) && !known.contains(&self.rows[i])
        })
    }
    pub fn supplement(&mut self) -> bool {
        let mut added = [0; 8];
        let mut budget = 15000;
        let mut known: HashSet<_> = self.indices(1).map(|i| self.rows[i].clone()).collect();
        for i in 0..self.rows.len() {
            let s = self.groups[i] / 3;
            if self.roles[i] != 3
                || self.excluded.contains(&i)
                || !self.differences.contains(&s)
                || added[s] >= 12
            {
                continue;
            }
            let cost = estimate_cost(&format_turn(&self.rows[i])) + 16;
            if cost > budget || !known.insert(self.rows[i].clone()) {
                continue;
            }
            budget -= cost;
            added[s] += 1;
            self.roles[i] = 1;
            self.extra.insert(i);
        }
        if added.iter().sum::<usize>() == 0 {
            return false;
        }
        self.query.clear();
        self.filter = 5;
        self.page = 0;
        self.refresh();
        true
    }
    pub fn action(&mut self, action: &str, value: usize, text: &str) -> Result<Screen, String> {
        match action {
            "mode" => {
                self.query.clear();
                self.mode = value.min(2);
                self.filter = 0;
                self.page = 0;
                self.extra.clear();
                self.select();
            }
            "search" => {
                self.query = text.trim().to_owned();
                self.page = 0;
                self.list();
            }
            "exclude-view" | "restore-view" => {
                // 按已显示的筛选结果跨页操作，绝不扩展到其它分组。
                if action == "restore-view" && self.filter == 4 {
                    for i in &self.view {
                        self.excluded.remove(i);
                    }
                } else if action == "exclude-view" && self.filter != 4 {
                    self.excluded.extend(self.view.iter().copied());
                }
                self.page = 0;
                self.refresh();
            }
            "filter" => {
                self.query.clear();
                self.filter = value;
                self.page = 0;
                self.list()
            }
            "prev" => self.page = self.page.saturating_sub(1),
            "next" => self.page = (self.page + 1).min(self.view.len().saturating_sub(1) / PAGE),
            "exclude" | "edit-row" => {
                let i = *self
                    .view
                    .get(self.page * PAGE + value)
                    .ok_or("请重新选择对话")?;
                if action == "edit-row" {
                    self.editing = Some(i)
                } else {
                    if !self.excluded.remove(&i) {
                        self.excluded.insert(i);
                    }
                    self.refresh()
                }
            }
            "apply-row" => {
                let i = self.editing.ok_or("请重新选择对话")?;
                let mut parsed = turns(text);
                if text.len() > super::super::LIMIT as usize
                    || parsed.len() != 1
                    || text.lines().any(|l| {
                        !l.trim().is_empty()
                            && !l.starts_with("目标：")
                            && !l.starts_with("上下文：")
                    })
                {
                    return Err("请保留一组问答，每行以“上下文：”或“目标：”开头".into());
                }
                let row = parsed.remove(0);
                if self.roles[i] == 2 && (row.0.is_empty() || format_turn(&row).len() > 1500) {
                    return Err("盲测需要问题，且整组不超过 1500 字节".into());
                }
                if self.rows.iter().enumerate().any(|(j, r)| {
                    i != j && r == &row && (self.roles[j] == 2) != (self.roles[i] == 2)
                }) {
                    return Err("盲测与其他问答重复，请调整或排除".into());
                }
                self.groups[i] = scene(&row) * 3 + self.groups[i] % 3;
                self.rows[i] = row;
                self.editing = None;
                self.refresh()
            }
            "cancel-row" => self.editing = None,
            "restore" => {
                self.excluded.clear();
                self.filter = 0;
                self.page = 0;
                self.refresh()
            }
            "exclude-all" => {
                self.excluded = (0..self.rows.len()).collect();
                self.filter = 4;
                self.page = 0;
                self.refresh()
            }
            "preview" => {}
            _ => return Err("未知筛选操作".into()),
        }
        let lines = self
            .view
            .iter()
            .skip(self.page * PAGE)
            .take(PAGE)
            .map(|&i| {
                let g = self.groups[i];
                let kind = if self.extra.contains(&i) {
                    "补样"
                } else {
                    ["", "提取", "盲测", "仅统计", "盲测副本"][self.roles[i]]
                };
                let title = format!(
                    "#{}　{kind} · {} · {}",
                    i + 1,
                    ["早期", "中期", "近期"][g % 3],
                    SCENES[g / 3],
                );
                (title, format_turn(&self.rows[i]).trim_end().to_owned())
            })
            .collect();
        Ok(Screen {
            summary: self.summary.clone(),
            usage: self.usage.clone(),
            speech: self.speech.clone(),
            counts: self.counts,
            invalid_reason: self.invalid_reason.clone(),
            matches: self.view.len() as i32,
            query: self.query.clone(),
            lines,
            page: self.page as i32,
            pages: self.view.len().div_ceil(PAGE) as i32,
            filter: self.filter as i32,
            mode: self.mode as i32,
            valid: self.valid,
            edit: self.editing.map(|i| format_turn(&self.rows[i])),
            excluded: self.excluded.len() as i32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(n: usize) -> String {
        (0..n)
            .map(|i| {
                format!(
                    "上下文：{}第{i}次\n目标：回复{i}结束\n",
                    [
                        "吃饭", "哈哈", "好累", "生气", "想你", "面试", "周末", "姐姐"
                    ][i % 8]
                )
            })
            .collect()
    }
    #[test]
    fn masked_review_bulk_actions_are_scoped_and_reversible() {
        let raw = sample(200).replace("回复", "[地址已遮盖]回复");
        let mut r = Review::new(&raw);
        let before = r.partition();
        let screen = r.action("filter", 7, "").unwrap();
        assert_eq!(screen.matches as usize, before.training.len());
        assert_eq!(
            screen.counts,
            [screen.matches, before.probes.len() as i32, screen.matches]
        );
        let matches = r.action("search", 0, "回复1").unwrap().matches;
        assert!(matches > 6 && matches < screen.matches);
        let updated = r.action("exclude-view", 0, "").unwrap();
        assert_eq!(updated.counts[2], screen.matches - matches);
        assert_eq!(
            r.partition().training.len() + matches as usize,
            before.training.len()
        );
        assert_eq!(r.partition().probes, before.probes);
        r.action("mode", 2, "").unwrap();
        assert_eq!(r.action("filter", 4, "").unwrap().matches, matches);
        r.action("restore-view", 0, "").unwrap();
        r.action("mode", 1, "").unwrap();
        assert_eq!(r.partition().training, before.training);
    }

    #[test]
    fn sampling_large_history_budget() {
        let mut review = Review::new(&sample(38432));
        let mut calls = vec![];
        for mode in 0..3 {
            let screen = review.action("mode", mode, "").unwrap();
            println!("{}", screen.summary);
            assert!(screen.valid);
            let part = review.partition();
            let plan = batches::Plan::new(&part).unwrap();
            calls.push(plan.calls(part.probes.len()));
            assert_eq!(screen.usage[4].1, format!("约 {} Token", plan.tokens));
            assert_eq!(
                screen.usage[6].1,
                format!("约 {} 次", plan.calls(part.probes.len()))
            );
            assert!(screen.summary.contains(&screen.speech[0].1));
            assert_eq!(part.probes.len(), if mode == 0 { 8 } else { 32 });
            assert_eq!(
                review
                    .indices(1)
                    .map(|i| review.groups[i])
                    .collect::<HashSet<_>>()
                    .len(),
                24
            );
        }
        assert!(calls[0] < calls[1] && calls[1] * 3 < calls[2]);
    }
    #[test]
    fn sampling_exclusions_and_local_blind_test() {
        let mut review = Review::new(&sample(200));
        let before = review.partition();
        review.action("filter", 1, "").unwrap();
        review.action("exclude", 0, "").unwrap();
        assert_eq!(review.partition().training.len() + 1, before.training.len());
        review.action("edit-row", 0, "").unwrap();
        assert!(review.action("apply-row", 0, "错误格式").is_err());
        review.action("apply-row", 0, "目标：更新").unwrap();
        let part = review.partition();
        assert_eq!(part.training[0].1, ["更新"]);
        let hidden = part
            .probes
            .iter()
            .map(|x| x.1[0].clone())
            .collect::<Vec<_>>();
        let mut cache = Checkpoint {
            prepared: Some(part),
            ..Default::default()
        };
        let mut calls = 0;
        let (_,report)=cache.resume("样本","","","",|_,_,_|Ok(()),|sys,data,_|{
 calls+=1;
 assert!(!hidden.iter().any(|v|data.contains(v)));
 assert!(!data.contains(&before.training[0].1[0]));
 if sys==EXTRACT||sys==batches::MERGE{return Ok(r#"{"rules":[]}"#.into())}
 if sys.contains("replies"){return Ok(json!({"replies":vec!["短";8]}).to_string())}
 Ok(r#"{"identity":"简练","address":"你","catchphrase":"","chat":"先关心再追问","speech":30,"initiative":20,"expression":40,"emoji":5}"#.into())
 }).unwrap();
        assert!(review.summary.contains(&format!("约 {calls} 次请求")));
        assert!(report.contains("本地盲测 32 组"));
        assert_eq!(cache.differences.len(), 32);
        assert!(!review.action("exclude-all", 0, "").unwrap().valid);
        assert!(review.action("restore", 0, "").unwrap().valid);
    }
    #[test]
    fn sampling_duplicate_isolation_and_supplement() {
        let text = sample(5000);
        let mut r = Review::new(&format!("{text}{text}"));
        let p = r.partition();
        assert!(p.probes.iter().all(|q| !p.training.contains(q)));
        let n = p.training.len();
        r.differences(&[0, 1, 2, 3]);
        assert!(r.supplement());
        assert!(r.view.iter().all(|i| r.extra.contains(i)));
        assert!(r.partition().training.len() > n);
        assert_eq!(r.partition().probes, p.probes);
    }
}
