//! 进程内分项 AI 用量统计与预算护栏。
//! 仅记录数值计数与状态，绝不保存对话正文、提示词或凭据。
//! 跨进程日账本独立于原有进程预算。
#[path = "ai_shared.rs"]
pub mod shared;

use std::sync::{Arc, Mutex, OnceLock};

/// 计费请求分类，按产品功能独立计量。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UsageKind {
    Chat,
    ImportAnalysis,
    LineGen,
    L2,
    L3,
    Summary,
    ConnectionTest,
    Assistant,
}

impl UsageKind {
    pub const ALL: [Self; 8] = [
        Self::Chat,
        Self::ImportAnalysis,
        Self::LineGen,
        Self::L2,
        Self::L3,
        Self::Summary,
        Self::ConnectionTest,
        Self::Assistant,
    ];

    pub const fn index(self) -> usize {
        match self {
            Self::Chat => 0,
            Self::ImportAnalysis => 1,
            Self::LineGen => 2,
            Self::L2 => 3,
            Self::L3 => 4,
            Self::Summary => 5,
            Self::ConnectionTest => 6,
            Self::Assistant => 7,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Chat => "聊天",
            Self::ImportAnalysis => "导入分析",
            Self::LineGen => "台词生成",
            Self::L2 => "L2 补货",
            Self::L3 => "L3 实时",
            Self::Summary => "对话摘要",
            Self::ConnectionTest => "渠道测试",
            Self::Assistant => "轻语指令解析",
        }
    }
}

/// 单一分类的累计统计；缺失实报用量单独计数，不记作 0 实报。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KindStats {
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub estimated_input_tokens: u64,
    pub unknown_input_count: u64,
    pub unknown_output_count: u64,
}

impl KindStats {
    /// 用于预算核算的累计消耗（实报输入 + 实报输出 + 缺失实报时的估算输入）。
    pub const fn counted_tokens(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.output_tokens)
            .saturating_add(self.estimated_input_tokens)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageSnapshot {
    pub scope: &'static str,
    pub by_kind: [(UsageKind, KindStats); UsageKind::ALL.len()],
    pub in_flight_reserved: u64,
    pub budget_tokens: Option<u64>,
}

impl UsageSnapshot {
    pub fn total_counted(&self) -> u64 {
        self.by_kind
            .iter()
            .fold(0u64, |acc, (_, s)| acc.saturating_add(s.counted_tokens()))
    }

    pub fn stats(&self, kind: UsageKind) -> KindStats {
        self.by_kind[kind.index()].1
    }

    /// 生成面向界面的简洁文本报告，明确标注仅覆盖当前进程。
    pub fn format_report(&self) -> String {
        let mut lines = Vec::new();
        let total = self.total_counted();
        let budget_line = match self.budget_tokens {
            Some(limit) => format!(
                "{} · 已计约 {} / {} Token（在途预留 {}）",
                self.scope, total, limit, self.in_flight_reserved
            ),
            None => format!(
                "{} · 已计约 {} Token（未设上限，在途预留 {}）",
                self.scope, total, self.in_flight_reserved
            ),
        };
        lines.push(budget_line);

        let mut any = false;
        for (kind, s) in self.by_kind {
            if s.requests == 0 {
                continue;
            }
            any = true;
            let mut detail = format!(
                "{}：{} 次 · 实报输入 {} · 实报输出 {}",
                kind.label(),
                s.requests,
                s.input_tokens,
                s.output_tokens
            );
            if s.estimated_input_tokens > 0 || s.unknown_input_count > 0 {
                detail.push_str(&format!(
                    " · 估算输入 {}（未知输入 {} 次）",
                    s.estimated_input_tokens, s.unknown_input_count
                ));
            }
            if s.unknown_output_count > 0 {
                detail.push_str(&format!(" · 未知输出 {} 次", s.unknown_output_count));
            }
            lines.push(detail);
        }
        if !any {
            lines.push("当前进程尚无计费请求记录。".into());
        }
        lines.join("\n")
    }
}

#[derive(Default)]
struct LedgerInner {
    stats: [KindStats; UsageKind::ALL.len()],
    in_flight_reserved: u64,
    budget_tokens: Option<u64>,
}

impl LedgerInner {
    fn total_counted(&self) -> u64 {
        self.stats
            .iter()
            .fold(0u64, |acc, s| acc.saturating_add(s.counted_tokens()))
    }
}

/// 线程安全的进程内用量账本，支持在途额度预留与预算硬停。
#[derive(Clone, Default)]
pub struct UsageLedger {
    inner: Arc<Mutex<LedgerInner>>,
}

impl UsageLedger {
    pub fn new(budget_tokens: Option<u64>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(LedgerInner {
                budget_tokens: budget_tokens.filter(|&v| v > 0),
                ..Default::default()
            })),
        }
    }

    pub fn set_budget(&self, budget_tokens: Option<u64>) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.budget_tokens = budget_tokens.filter(|&v| v > 0);
        }
    }

    pub fn budget(&self) -> Option<u64> {
        self.inner.lock().ok().and_then(|g| g.budget_tokens)
    }

    /// 发起计费请求前预留「估算输入 + 输出上限」额度。
    /// 预算不足时拒绝请求，绝不自动切换渠道。
    pub fn reserve(
        &self,
        kind: UsageKind,
        estimated_input: usize,
        max_output: u32,
    ) -> Result<UsageReservation, String> {
        let est_in = estimated_input as u64;
        let reserved = est_in.saturating_add(max_output as u64);
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "用量统计状态不可用".to_string())?;
        if let Some(limit) = guard.budget_tokens {
            let projected = guard
                .total_counted()
                .saturating_add(guard.in_flight_reserved)
                .saturating_add(reserved);
            if projected > limit {
                return Err(format!(
                    "已接近或超过预算上限（{limit} Token），已停止新的计费请求，不会自动切换渠道"
                ));
            }
        }
        guard.in_flight_reserved = guard.in_flight_reserved.saturating_add(reserved);
        Ok(UsageReservation {
            ledger: self.clone(),
            kind,
            estimated_input: est_in,
            reserved,
            active: true,
        })
    }

    /// 直接记录一次已完成请求的用量（用于外部或测试场景）。
    pub fn record_direct(
        &self,
        kind: UsageKind,
        input: Option<u64>,
        output: Option<u64>,
        estimated_input: usize,
    ) {
        if let Ok(mut guard) = self.inner.lock() {
            record_into(
                &mut guard.stats[kind.index()],
                input,
                output,
                estimated_input as u64,
            );
        }
    }

    pub fn snapshot(&self) -> UsageSnapshot {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let by_kind = UsageKind::ALL.map(|kind| (kind, guard.stats[kind.index()]));
        UsageSnapshot {
            scope: "当前进程统计（不含其他独立进程）",
            by_kind,
            in_flight_reserved: guard.in_flight_reserved,
            budget_tokens: guard.budget_tokens,
        }
    }
}

fn record_into(
    target: &mut KindStats,
    input: Option<u64>,
    output: Option<u64>,
    estimated_input: u64,
) {
    target.requests = target.requests.saturating_add(1);
    match input {
        Some(v) => target.input_tokens = target.input_tokens.saturating_add(v),
        None => {
            target.estimated_input_tokens = target
                .estimated_input_tokens
                .saturating_add(estimated_input);
            target.unknown_input_count = target.unknown_input_count.saturating_add(1);
        }
    }
    match output {
        Some(v) => target.output_tokens = target.output_tokens.saturating_add(v),
        None => {
            target.unknown_output_count = target.unknown_output_count.saturating_add(1);
        }
    }
}

/// 在途请求额度守卫：提交时记账并释放预留；提前丢弃（取消或网络错误）时自动归还预留额度。
pub struct UsageReservation {
    ledger: UsageLedger,
    kind: UsageKind,
    estimated_input: u64,
    reserved: u64,
    active: bool,
}

impl UsageReservation {
    pub fn commit(mut self, input: Option<u64>, output: Option<u64>) {
        if !self.active {
            return;
        }
        self.active = false;
        if let Ok(mut guard) = self.ledger.inner.lock() {
            guard.in_flight_reserved = guard.in_flight_reserved.saturating_sub(self.reserved);
            record_into(
                &mut guard.stats[self.kind.index()],
                input,
                output,
                self.estimated_input,
            );
        }
    }
}

impl Drop for UsageReservation {
    fn drop(&mut self) {
        if self.active {
            self.active = false;
            if let Ok(mut guard) = self.ledger.inner.lock() {
                guard.in_flight_reserved = guard.in_flight_reserved.saturating_sub(self.reserved);
            }
        }
    }
}

static GLOBAL_LEDGER: OnceLock<UsageLedger> = OnceLock::new();

/// 获取当前进程共享的用量账本。
pub fn global() -> &'static UsageLedger {
    GLOBAL_LEDGER.get_or_init(UsageLedger::default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_test_is_counted_separately() {
        let ledger = UsageLedger::new(Some(32));
        ledger
            .reserve(UsageKind::ConnectionTest, 8, 16)
            .unwrap()
            .commit(Some(8), Some(1));
        let snapshot = ledger.snapshot();
        assert_eq!(snapshot.total_counted(), 9);
        assert_eq!(snapshot.stats(UsageKind::Chat).requests, 0);
        assert!(snapshot.format_report().contains("渠道测试"));
        assert!(ledger.reserve(UsageKind::ConnectionTest, 8, 16).is_err());
    }

    #[test]
    fn ledger_tracks_categories_and_unknown_usage() {
        let ledger = UsageLedger::new(None);
        let r1 = ledger.reserve(UsageKind::Chat, 120, 200).unwrap();
        r1.commit(Some(110), Some(30));

        let r2 = ledger.reserve(UsageKind::Summary, 80, 160).unwrap();
        r2.commit(None, None);

        ledger.record_direct(UsageKind::L2, Some(300), Some(150), 280);
        ledger.record_direct(UsageKind::L3, None, Some(12), 60);
        ledger.record_direct(UsageKind::ImportAnalysis, Some(500), None, 480);
        ledger.record_direct(UsageKind::LineGen, Some(400), Some(200), 390);

        let snap = ledger.snapshot();
        assert_eq!(snap.in_flight_reserved, 0);
        assert_eq!(snap.stats(UsageKind::Chat).input_tokens, 110);
        assert_eq!(snap.stats(UsageKind::Chat).output_tokens, 30);
        assert_eq!(snap.stats(UsageKind::Summary).estimated_input_tokens, 80);
        assert_eq!(snap.stats(UsageKind::Summary).unknown_input_count, 1);
        assert_eq!(snap.stats(UsageKind::Summary).unknown_output_count, 1);
        assert_eq!(snap.stats(UsageKind::L3).unknown_input_count, 1);
        assert_eq!(
            snap.stats(UsageKind::ImportAnalysis).unknown_output_count,
            1
        );

        let report = snap.format_report();
        assert!(report.contains("当前进程统计"));
        assert!(report.contains("聊天"));
        assert!(report.contains("对话摘要"));
        assert!(report.contains("L2 补货"));
        assert!(report.contains("L3 实时"));
        assert!(report.contains("导入分析"));
        assert!(report.contains("台词生成"));
    }

    #[test]
    fn ledger_budget_reserves_in_flight_and_releases_on_drop() {
        let ledger = UsageLedger::new(Some(500));
        // 预留 150 + 200 = 350，剩余 150
        let first = ledger.reserve(UsageKind::Chat, 150, 200).unwrap();
        assert_eq!(ledger.snapshot().in_flight_reserved, 350);

        // 并发第二笔需要 100 + 100 = 200 > 150，必须被拦截
        let blocked = ledger.reserve(UsageKind::Summary, 100, 100);
        assert!(blocked.is_err());

        // 第一笔取消（Drop），释放 350 在途额度
        drop(first);
        assert_eq!(ledger.snapshot().in_flight_reserved, 0);

        // 释放后再次申请应通过，实际提交 120 + 40 = 160
        let retry = ledger.reserve(UsageKind::Chat, 150, 200).unwrap();
        retry.commit(Some(120), Some(40));
        assert_eq!(ledger.snapshot().total_counted(), 160);

        // 再次申请 200 + 200 = 400 -> 160 + 400 = 560 > 500，拒绝
        assert!(ledger.reserve(UsageKind::Chat, 200, 200).is_err());
    }
}
