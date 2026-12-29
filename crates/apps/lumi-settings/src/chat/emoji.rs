//! 表情只参与展示，查找、复制、历史和模型上下文继续使用原文。
use super::ChatHost;
use crate::ChatPart;
use slint::{ModelRc, VecModel};
use std::sync::OnceLock;

// 微信 miniprogram-component-plus 706e3e25 的 emoji_data.ts 和 emoji_positon.less。
// assets/wechat-emoji.png 为 11 列图集，每格 64px，相邻两格间隔 2px。
// https://res.wx.qq.com/op_res/eROMsLpnNC10dC40vzF8qviz63ic7ATlbGg20lr5pYykOwHRbLZFUhgg23RtVorX
const NAMES: [&str; 110] = [
    "右哼哼",
    "奸笑",
    "红包",
    "生病",
    "冷汗",
    "惊恐",
    "Emm",
    "得意",
    "菜刀",
    "太阳",
    "强壮",
    "捂脸",
    "机智",
    "耶",
    "尴尬",
    "抓狂",
    "流汗",
    "社会社会",
    "擦汗",
    "西瓜",
    "拥抱",
    "破涕为笑",
    "皱眉",
    "鸡",
    "微笑",
    "发怒",
    "吐",
    "憨笑",
    "旺柴",
    "抠鼻",
    "啤酒",
    "强",
    "笑脸",
    "调皮",
    "呲牙",
    "惊讶",
    "难过",
    "色",
    "悠闲",
    "疑问",
    "鼓掌",
    "害羞",
    "睡",
    "无语",
    "偷笑",
    "愉快",
    "白眼",
    "傲慢",
    "困",
    "发呆",
    "好的",
    "坏笑",
    "咖啡",
    "弱",
    "失望",
    "奋斗",
    "咒骂",
    "吃瓜",
    "加油",
    "汗",
    "天啊",
    "打脸",
    "左哼哼",
    "饭",
    "握手",
    "吐舌",
    "哇",
    "嘘",
    "晕",
    "衰",
    "骷髅",
    "敲打",
    "再见",
    "嘿哈",
    "猪头",
    "胜利",
    "恐惧",
    "哈欠",
    "鄙视",
    "委屈",
    "流泪",
    "快哭了",
    "阴险",
    "亲亲",
    "可怜",
    "玫瑰",
    "抱拳",
    "脸红",
    "凋谢",
    "嘴唇",
    "爱心",
    "心碎",
    "蛋糕",
    "闭嘴",
    "炸弹",
    "便便",
    "月亮",
    "勾引",
    "合十",
    "拳头",
    "OK",
    "大哭",
    "跳跳",
    "发抖",
    "怄火",
    "转圈",
    "礼物",
    "庆祝",
    "鬼魂",
    "撇嘴",
];

fn index(name: &str) -> Option<i32> {
    static LOOKUP: OnceLock<std::collections::HashMap<&str, i32>> = OnceLock::new();
    LOOKUP
        .get_or_init(|| {
            NAMES
                .iter()
                .enumerate()
                .map(|(i, &n)| (n, i as i32))
                .collect()
        })
        .get(name)
        .copied()
}

pub(super) fn bind<H: ChatHost>(ui: &H) {
    ui.chat().set_emoji_names(ModelRc::new(VecModel::from(
        NAMES
            .iter()
            .map(|&n| n.into())
            .collect::<Vec<slint::SharedString>>(),
    )));
    let weak = ui.as_weak();
    ui.chat().on_draft_changed(move |text| {
        if let Some(ui) = weak.upgrade() {
            ui.chat().set_draft_parts(draft_parts(&text));
        }
    });
    let weak = ui.as_weak();
    ui.chat().on_insert_emoji(move |name, anchor, cursor| {
        let Some(ui) = weak.upgrade() else { return 0 };
        let mut draft = ui.chat().get_draft().to_string();
        let (start, end) = if anchor < 0 || cursor < 0 {
            (draft.len(), draft.len())
        } else {
            let s = anchor.min(cursor) as usize;
            let e = anchor.max(cursor) as usize;
            if draft.get(s..e).is_some() {
                (s, e)
            } else {
                (draft.len(), draft.len())
            }
        };
        let token = format!("[{name}]");
        draft.replace_range(start..end, &token);
        ui.chat().set_draft_parts(draft_parts(&draft));
        ui.chat().set_draft(draft.into());
        (start + token.len()) as i32
    });
    let weak = ui.as_weak();
    ui.chat().on_backspace_emoji(move |anchor, cursor| {
        if anchor != cursor || cursor <= 0 {
            return -1;
        }
        let Some(ui) = weak.upgrade() else { return -1 };
        let mut draft = ui.chat().get_draft().to_string();
        let cur = cursor as usize;
        if let Some(start) = find_emoji_token_before(&draft, cur) {
            draft.replace_range(start..cur, "");
            ui.chat().set_draft_parts(draft_parts(&draft));
            ui.chat().set_draft(draft.into());
            start as i32
        } else {
            -1
        }
    });
}

fn find_emoji_token_before(draft: &str, cursor: usize) -> Option<usize> {
    if cursor == 0 || cursor > draft.len() || !draft.is_char_boundary(cursor) {
        return None;
    }
    let prefix = &draft[..cursor];
    let last = prefix.chars().next_back()?;
    let (open, close_len) = match last {
        ']' => ('[', 1),
        '】' => ('【', '】'.len_utf8()),
        _ => return None,
    };
    let inner_end = prefix.len() - close_len;
    let body = &prefix[..inner_end];
    let (open_pos, _) = body.char_indices().rev().take(8).find(|&(_, c)| c == open)?;
    let name = &body[open_pos + open.len_utf8()..];
    index(name)?;
    Some(open_pos)
}

fn part(text: &str, cell: i32) -> ChatPart {
    ChatPart {
        text: text.into(),
        cell,
    }
}

fn push_draft_text(parts: &mut Vec<ChatPart>, text: &str) {
    let flat = text.replace("\r\n", " ").replace(['\r', '\n'], " ");
    if !flat.is_empty() {
        parts.push(part(&flat, -1));
    }
}

/// 仅扫描方括号与中文括号标记，供输入框上方单行实时预览使用。
pub(super) fn draft_parts(body: &str) -> ModelRc<ChatPart> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut has_emoji = false;
    for (offset, ch) in body.char_indices() {
        let close = match ch {
            '[' => ']',
            '【' => '】',
            _ => continue,
        };
        let rest = &body[offset + ch.len_utf8()..];
        let Some(end) = rest
            .char_indices()
            .take(8)
            .find(|&(_, c)| c == close)
            .map(|(i, _)| i)
        else {
            continue;
        };
        let name = &rest[..end];
        if let Some(cell) = index(name) {
            if offset > start {
                push_draft_text(&mut parts, &body[start..offset]);
            }
            parts.push(part(name, cell));
            has_emoji = true;
            start = offset + ch.len_utf8() + name.len() + close.len_utf8();
        }
    }
    if !has_emoji {
        return ModelRc::default();
    }
    if start < body.len() {
        push_draft_text(&mut parts, &body[start..]);
    }
    ModelRc::new(VecModel::from(parts))
}

pub(super) fn parts(body: &str) -> ModelRc<ChatPart> {
    // 仅白名单内的独立语气词允许省略括号，避免把“好的”“饭”等普通回复替换成图片。
    let tail = body.trim_end_matches(|c: char| c.is_whitespace() || "。，！？!?".contains(c));
    let bare = tail.split_whitespace().next_back().filter(|s| {
        matches!(
            *s,
            "捂脸"
                | "偷笑"
                | "旺柴"
                | "破涕为笑"
                | "呲牙"
                | "流泪"
                | "嘿哈"
                | "坏笑"
                | "吃瓜"
                | "笑脸"
                | "皱眉"
                | "大哭"
                | "白眼"
        )
    });
    let mut parts = Vec::new();
    let mut start = 0;
    for (offset, ch) in body.char_indices() {
        let close = match ch {
            '[' => ']',
            '【' => '】',
            _ => continue,
        };
        let rest = &body[offset + ch.len_utf8()..];
        // 限制向前查找长度，避免大量未闭合括号导致平方级扫描。
        let Some(end) = rest
            .char_indices()
            .take(8)
            .find(|&(_, c)| c == close)
            .map(|(i, _)| i)
        else {
            continue;
        };
        let name = &rest[..end];
        if let Some(cell) = index(name) {
            if offset > start {
                parts.push(part(&body[start..offset], -1));
            }
            parts.push(part(name, cell));
            start = offset + ch.len_utf8() + name.len() + close.len_utf8();
        }
    }
    if let Some(name) = bare
        && let Some(cell) = index(name)
    {
        let offset = tail.len() - name.len();
        if offset > start {
            parts.push(part(&body[start..offset], -1));
        }
        parts.push(part(name, cell));
        start = tail.len();
    }
    if parts.is_empty() {
        return ModelRc::default();
    }
    if start < body.len() {
        parts.push(part(&body[start..], -1));
    }
    ModelRc::new(VecModel::from(parts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Model;
    #[test]
    fn resolves_cells_without_changing_normal_sentences() {
        for (i, name) in NAMES.iter().enumerate() {
            assert_eq!(index(name), Some(i as i32));
        }
        assert_eq!(parts("晚安 捂脸！").row_data(1).unwrap().cell, 11);
        assert_eq!(parts("[捂脸]【旺柴】").row_data(1).unwrap().cell, 28);
        for text in ["好的", "她捂脸笑了", "[未知]", "我吃了 饭", "[捂脸"] {
            assert_eq!(parts(text).row_count(), 0);
        }
    }

    #[test]
    fn draft_preview_and_whole_token_backspace() {
        assert_eq!(draft_parts("晚安 旺柴").row_count(), 0);
        assert_eq!(draft_parts("[未知] 你好").row_count(), 0);
        let dp = draft_parts("你好\n[旺柴]【捂脸】!");
        assert_eq!(dp.row_count(), 4);
        assert_eq!(dp.row_data(0).unwrap().text, "你好 ");
        assert_eq!(dp.row_data(1).unwrap().cell, 28);
        assert_eq!(dp.row_data(2).unwrap().cell, 11);
        assert_eq!(dp.row_data(3).unwrap().text, "!");

        let s1 = "嗨[旺柴]";
        assert_eq!(find_emoji_token_before(s1, s1.len()), Some("嗨".len()));
        assert_eq!(find_emoji_token_before(s1, s1.len() - 1), None);
        let s2 = "嗨【捂脸】";
        assert_eq!(find_emoji_token_before(s2, s2.len()), Some("嗨".len()));
        let s3 = "[未知]";
        assert_eq!(find_emoji_token_before(s3, s3.len()), None);
    }
}
