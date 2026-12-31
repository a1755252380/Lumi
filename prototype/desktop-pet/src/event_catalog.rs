//! 只在测试中生成角色共用事件表，避免运行时读取文档。
use crate::{
    behavior::{Body, NAMES, POSES, Pose, Pose::*},
    scenes::Scenes,
};
use std::{fmt::Write, fs, path::Path};

fn brief(pose: Pose) -> (&'static str, &'static str) {
    match pose {
        Idle => ("默认、动作收尾", "呼吸、眨眼，走动时交替迈步"),
        Watch => ("靠近、轻点、掠过", "眼神追随，离开回正"),
        Pet => ("摸头、醒来", "闭眼迎手，持续抚摸可延长"),
        Sleep => ("长时间空闲", "放松入睡，保持睡姿"),
        Wake => ("睡眠中返回或摸头", "睁眼起身，接蹭手"),
        Held => ("拖动", "按抓点悬挂，换向时自然回摆"),
        Fall => ("松手、停靠失效", "承接拎起姿势，向下落"),
        Land => ("触地、停靠、联动", "屈膝缓冲，再站稳"),
        Doze => ("空闲", "眼皮下垂，点头打盹"),
        Work => ("忙碌、联动", "进入专注姿势，保持工作节奏"),
        Wave => ("主动招呼、联动", "抬手挥动，等候回应"),
        Eat => ("自主，饭点优先", "端起食物、进食、放下"),
        Read => ("自主、摸头后续读", "翻页，保留被打断的进度"),
        Bubbles => ("自主", "吹气，泡泡从嘴边飘出"),
        Splash => ("自主", "蓄力喷水，水花散开"),
        Hearts => ("连续摸头、心情好、联动", "比心，爱心向上飘散"),
        Stretch => ("自主、进食后、工作或专注结束", "抬臂伸展，放松回正"),
        Music => ("自主、联动", "合拍摇摆，不依赖音频"),
        Think => ("自主、联动", "托腮思考，视线停顿"),
        Tea => ("自主", "端杯、抿一口、放下"),
        Photo => ("自主", "举相机、拍照、收起，仅动画"),
        Flowers => ("自主", "靠近花朵，闭眼闻香"),
        Gift => ("自主", "捧起礼物，朝内递出"),
        Bounce => ("自主", "蓄力、跳跃、缓冲着地"),
        TailWag => ("自主", "摆尾或摆动角色特有部件"),
        Yawn => ("自主", "张口打哈欠，眯眼回神"),
        StarGaze => ("自主", "抬头仰望，星光闪烁"),
        Shy => ("自主", "脸红、遮脸、悄悄抬头"),
        Spin => ("自主", "侧身、背面、另一侧、正面"),
        Cheer => ("自主", "举拳鼓劲，配合身体起伏"),
        Dizzy => ("快速来回晃动指针", "左右摇晃，逐渐回稳"),
        Butterfly => ("仅预览", "发现、交替跑步、伸手扑蝶、落地"),
        Sneeze => ("仅预览", "揉鼻、吸气、捂嘴、恢复"),
        Wish => ("仅预览", "合手许愿，流星划过"),
        BubbleBall => ("仅预览", "屈膝、顶球两次、泡泡破裂"),
        Peek => ("沿边巡游到端点", "藏身、向内探头、缩回再现身"),
        PopUp => ("仅预览", "下沉、冒头、招手、落稳"),
        Skid => ("仅预览", "起跑、急停、后仰、站稳"),
        Bow => ("仅预览", "双脚固定，合手俯身、起身点头"),
        Sweep => ("日间自主", "按活动范围分三步推扫，收帚停步，最后擦汗"),
        Wipe => ("日间自主", "高低擦拭，亮光与点赞"),
        Garden => ("日间自主", "花盆固定，浇水、花苞、开花"),
        Cuddle => ("日间自主", "捧起玩偶、贴脸、举高"),
        Fish => ("仅预览", "握竿等待、惊醒、收线展示"),
        Rain => ("仅预览", "撑伞、跃起踩水、收伞"),
        Balloon => ("仅预览", "抓绳升空、随风漂移，落回起点"),
        Scout => ("日间自主", "展开镜筒、观察、指向发现"),
    }
}

// 直接读取样机面板的三个并行数组；面板重构时明确报告缺失的标记。
fn list<'a>(source: &'a str, prefix: &str) -> Vec<&'a str> {
    source
        .split_once(prefix)
        .unwrap_or_else(|| panic!("找不到面板标记 {prefix}"))
        .1
        .split_once(']')
        .unwrap()
        .0
        .split(',')
        .map(|s| s.trim().trim_matches('"'))
        .collect()
}
fn catalog() -> String {
    let panel = include_str!("../ui/panel.rs");
    let (_, after) = panel.split_once("for title[i] in [").expect("动作分组");
    let groups = list(panel, "for title[i] in [");
    let labels = list(after, "for name[i] in [");
    let icons = list(after, "root.icons[[");
    let ids = list(after, "root.action([");
    assert_eq!(labels.len(), icons.len());
    assert_eq!(labels.len(), ids.len());
    assert_eq!(groups.len(), labels.len().div_ceil(8));
    let mut seen = [false; POSES.len() + 1];
    let mut md = format!(
        "## 动作清单\n\n共 {} 个入口、{} 种姿势。两种拎起共用 `Held`，按抓取方式分别验收。\n",
        labels.len(),
        POSES.len()
    );
    for (i, label) in labels.iter().enumerate() {
        if i % 8 == 0 {
            writeln!(md,"\n### {}\n\n| 入口 | 动作键 | 编号 | 秒 | 预览以外的来源 | 角色表现要点 |\n| --- | --- | ---: | ---: | --- | --- |",groups[i/8]).unwrap();
        }
        let icon = icons[i].parse::<usize>().unwrap();
        assert!(!seen[icon], "重复图标 {icon}");
        seen[icon] = true;
        let pose = POSES.get(icon).copied().unwrap_or(Held);
        let key = match (pose, ids[i]) {
            (Held, "84") => "Held.dangle".to_owned(),
            (Held, "15") => "Held.waist".to_owned(),
            _ => {
                assert_eq!(*label, NAMES[icon]);
                assert_eq!(pose as usize, icon);
                format!("{pose:?}")
            }
        };
        let (trigger, detail) = match key.as_str() {
            "Held.dangle" => ("拖动", "腰背提起，手脚下垂，发梢和四肢滞后摆动"),
            "Held.waist" => ("拖动", "腰侧抓点跟手，身体随拖动倾斜"),
            _ => brief(pose),
        };
        writeln!(
            md,
            "| {label} | `{key}` | {} | {} | {trigger} | {detail} |",
            ids[i],
            pose.duration()
        )
        .unwrap();
    }
    assert!(seen.into_iter().all(|v| v), "缺少面板动作");
    md.push_str("\n## 本地联动事件\n\n开始与结束成对处理。同一时间只保持一个场景，重复开始、无对应开始的结束或过期消息会被忽略。直接互动、手动预览或安静模式可中断场景。\n\n| 面板编号 | 事件 | 响应姿势 |\n| ---: | --- | --- |\n");
    let scene_panel = panel
        .split_once("if root.tab==2:Rectangle")
        .expect("联动页")
        .1;
    for (slot, group) in list(scene_panel, "for name[i] in [").iter().enumerate() {
        // 上一对的收尾姿势（如落地）可能会阻止下一对开始。
        let mut scenes = Scenes::default();
        let mut b = Body::default();
        for command in [slot * 2, slot * 2 + 1] {
            scenes.accept(&mut b, command as u64 + 1, command, false);
            assert_eq!(
                scenes.active,
                command.is_multiple_of(2).then_some(slot),
                "{group} 联动未生效"
            );
            writeln!(md, "| {} | {} | `{:?}` |", 70 + command, b.reason, b.pose).unwrap();
        }
    }
    md
}

#[test]
fn event_catalog_sync() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("pets/事件与动作.md");
    let raw = fs::read_to_string(&path).unwrap();
    let doc = raw.replace("\r\n", "\n");
    let (head, body) = doc
        .split_once("<!-- catalog:start -->")
        .expect("缺少动作表开始标记");
    let (old, tail) = body
        .split_once("<!-- catalog:end -->")
        .expect("缺少动作表结束标记");
    let table = format!("\n\n{}\n", catalog());
    if old == table {
        return;
    }
    if std::env::var("LUMIPET_UPDATE_EVENTS").as_deref() == Ok("1") {
        let next = format!("{head}<!-- catalog:start -->{table}<!-- catalog:end -->{tail}");
        fs::write(
            path,
            if raw.contains("\r\n") {
                next.replace('\n', "\r\n")
            } else {
                next
            },
        )
        .unwrap();
    } else {
        let changed = old.lines().zip(table.lines()).find(|(a, b)| a != b);
        panic!("请按 pets/事件与动作.md 末尾步骤同步更新。首处差异 {changed:?}");
    }
}
