use super::super::{BATCH, EVENTS, next_batch};
use super::*;

#[test]
fn truncated_batch_expands_splits_and_resumes_without_rebilling() {
    let sample = "目标：第一句\n\n目标：第二句";
    let mut cache = Checkpoint::default();
    let mut calls = Vec::new();
    let error = cache
        .resume(
            "名字",
            sample,
            "",
            "",
            |_, _, _| Ok(()),
            |_, data, max| {
                calls.push(max);
                if data.contains("第一句") && data.contains("第二句") {
                    return Err("模型达到输出上限，结果被截断".into());
                }
                if data.contains("第二句") {
                    return Err("连接失败".into());
                }
                Ok(r#"{"rules":[{"layer":"语言","rule":"短句","support":[1]}]}"#.into())
            },
        )
        .unwrap_err();
    assert_eq!(calls, [4096, 8192, 8192, 8192]);
    assert!(error.contains("1/4"));
    let (p, _) = cache
        .resume(
            "名字",
            sample,
            "",
            "",
            |step, _, _| {
                assert!(step >= 1, "已完成的批次无需重新显示进度");
                Ok(())
            },
            |sys, data, max| {
                assert_eq!(max, 8192);
                assert!(!data.contains("第一句"));
                if sys == EXTRACT {
                    Ok(r#"{"rules":[{"layer":"语言","rule":"短句","support":[2]}]}"#.into())
                } else if sys == batches::MERGE {
                    Ok(r#"{"rules":[{"layer":"语言","rule":"短句","support":[1,2]}]}"#.into())
                } else {
                    Ok(PROFILE.into())
                }
            },
        )
        .unwrap();
    assert!(p.soul.style_notes.contains("短句"));
}

#[test]
fn truncation_stops_at_limit_and_respects_cancellation() {
    for cancel in [true, false] {
        let mut calls = 0;
        let e = Checkpoint::default()
            .resume(
                "测试",
                "目标：单条",
                "",
                "",
                |_, _, stage| {
                    if cancel && stage.contains("重试") {
                        Err("取消".into())
                    } else {
                        Ok(())
                    }
                },
                |_, _, _| {
                    calls += 1;
                    Err("模型达到输出上限，结果被截断".into())
                },
            )
            .unwrap_err();
        assert_eq!(calls, if cancel { 1 } else { 2 });
        assert!(e.contains(if cancel { "取消" } else { "输出上限" }));
    }
}

#[test]
fn full_range_masked_preview_preserves_long_text_and_excludes_local_tail() {
    use super::super::{History, parse_log};
    let mut raw = String::from(
        "2025-05-01 08:00:00 对方: 无关片段\n2025-05-01 10:00:00 对方: 第一问\n2025-05-01 10:00:01 对方: 第二问\n",
    );
    for i in 0..100 {
        raw.push_str(&format!(
            "2025-05-01 10:{:02}:{:02} 小林: {} 唯一文本第{i}条 test@example.org\n",
            1 + i / 60,
            i % 60,
            "长".repeat(110)
        ));
    }
    let log = History {
        rows: parse_log(&raw).unwrap(),
        people: vec!["小林".into(), "对方".into()],
        bytes: 0,
    };
    let (summary, sample, local) = log.sample(0, "2025-05-01", "2025-05-01").unwrap();
    assert!(summary.contains("Token") && sample.contains("第一问") && sample.contains("第二问"));
    assert!(!sample.contains("无关片段") && !sample.contains("example.org"));
    for i in 0..100 {
        let marker = format!("唯一文本第{i}条");
        assert_eq!(sample.matches(&marker).count(), usize::from(i < 96));
        assert_eq!(local.contains(&marker), i >= 96);
    }
}

#[test]
fn cancel_retry_and_merge_keep_distinct_source_ids() {
    let sample = (1..=6)
        .map(|i| format!("目标：{i}{}", "长".repeat(2100)))
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut cache = Checkpoint::default();
    let mut seen = Vec::new();
    let mut merges = 0;
    let mut ask = |sys: &str, data: &str, _| -> Result<String, String> {
        let input: Value = serde_json::from_str(data).unwrap();
        if sys == EXTRACT {
            let id = input["对话"][0]["发言"][0]["编号"].as_u64().unwrap();
            seen.push(id);
            Ok(json!({"rules":[{"layer":"语言","rule":"喜欢长句","support":[id]}]}).to_string())
        } else if sys == batches::MERGE {
            merges += 1;
            assert!(!data.contains("长长长"));
            let ids: Vec<_> = (1..=input["候选"].as_array().unwrap().len()).collect();
            Ok(json!({"rules":[{"layer":"语言","rule":"喜欢长句","support":ids}]}).to_string())
        } else {
            Ok(PROFILE.into())
        }
    };
    let error = cache
        .resume(
            "名字",
            &sample,
            "",
            "",
            |step, total, _| {
                assert_eq!(total, 10);
                if step == 2 {
                    Err("暂停".into())
                } else {
                    Ok(())
                }
            },
            &mut ask,
        )
        .unwrap_err();
    assert!(error.contains("2/10"));
    let (p, report) = cache
        .resume("名字", &sample, "", "", |_, _, _| Ok(()), &mut ask)
        .unwrap();
    assert_eq!(seen, [1, 2, 3, 4, 5, 6]);
    assert_eq!(merges, 3);
    assert_eq!(cache.evidence.len(), 8);
    assert!(cache.evidence[0].contains("长长长"));
    assert!(report.contains("支持6轮") && p.soul.style_notes.contains("长句"));
    assert!(cache.answers.is_empty());
}

#[test]
fn retry_discards_bad_response_and_invalidates_edited_material() {
    let mut cache = Checkpoint::default();
    let sample = "目标：原始资料";
    let bad = cache.resume(
        "名字",
        sample,
        "",
        "",
        |_, _, _| Ok(()),
        |_, _, _| Ok(r#"{"rules":[{"layer":"语言","rule":"越界","support":[2]}]}"#.into()),
    );
    assert!(bad.is_err() && cache.answers.is_empty());
    let fail = cache.resume(
        "名字",
        sample,
        "",
        "",
        |_, _, _| Ok(()),
        |sys, _, _| {
            if sys == EXTRACT {
                Ok(r#"{"rules":[]}"#.into())
            } else {
                Err("连接失败".into())
            }
        },
    );
    assert!(fail.is_err() && cache.answers.len() == 1);
    let mut sent = 0;
    cache
        .resume(
            "名字",
            "目标：已修改",
            "",
            "",
            |_, _, _| Ok(()),
            |sys, data, _| {
                sent += 1;
                assert!(!data.contains("原始资料"));
                Ok(if sys == EXTRACT {
                    r#"{"rules":[]}"#
                } else {
                    PROFILE
                }
                .into())
            },
        )
        .unwrap();
    assert_eq!(sent, 2);
}

const PROFILE: &str = r#"{"identity":"简练","address":"你","catchphrase":"","chat":"先关心再追问","speech":30,"initiative":20,"expression":40,"emoji":5}"#;

#[test]
fn evidence_rejects_invalid_ids_bursts_and_conflicts() {
    let layers = verify(
        r#"{"rules":[
      {"layer":"情绪","rule":"同轮连发","support":[1,2]},
      {"layer":"语言","rule":"无效行","support":[0,8]},
      {"layer":"情境","rule":"冲突项","support":[1,3],"against":[4,5]},
      {"layer":"例外","rule":"难过时停止调侃","support":[3,4],"against":[5]},
      {"layer":"自称","rule":"姐","support":[3,4]},
      {"layer":"边界","rule":"避免追问","support":[1]}
    ]}"#,
        &[0, 0, 1, 2, 3],
    )
    .unwrap();
    assert_eq!(layers.behavior.len(), 1);
    assert!(layers.behavior[0].contains("难过时"));
    assert_eq!(layers.title, "姐");
    assert_eq!(layers.boundaries, ["避免追问"]);
    let report = layers.report.join("");
    assert!(report.contains("待核实") && report.contains("冲突") && !report.contains("无效行"));
}

#[test]
fn blind_calibration_keeps_answer_local() {
    let sample = "上下文：忙吗\n目标：好叭！\n上下文：在吗\n目标：好叭！\n上下文：下班没\n目标：刚走\n上下文：吃了没\n目标：吃了\n上下文：校准问题\n目标：独立答案";
    let mut calls = 0;
    let (p,report)=run("本地昵称",sample,"朋友","私人背景",|_,input|{
        calls+=1;
        assert!(!input.contains("本地昵称"));
        assert!(!input.contains("独立答案"));
        if calls<3{assert!(!input.contains("校准问题"));}
        match calls{
            1=>{
                assert!(input.contains(r#"["好叭",2]"#));
                Ok(r#"{"rules":[{"layer":"语言","rule":"用叭收尾","support":[1,2]},{"layer":"低偏好","rule":"少用长句","support":[2,4]}]}"#.into())
            }
            2=>{assert!(input.contains("少用长句"));Ok(PROFILE.into())}
            3=>{assert!(input.contains("校准问题"));Ok(r#"{"replies":["模拟回答"]}"#.into())}
            _=>panic!(),
        }
    }).unwrap();
    assert_eq!(calls, 3);
    let voice = super::super::extract_voice_samples(sample, 24);
    assert!(!voice.is_empty() && voice.iter().all(|(_, r)| !r.contains("独立答案")));
    assert!(report.contains("1 组断句条数相同"));
    assert!(report.contains("模拟回答") && report.contains("独立答案"));
    assert!(!serde_json::to_string(&p).unwrap().contains("独立答案"));
    let p = next_batch(p, |_, input| {
        assert!(
            !input.contains("私人背景")
                && !input.contains("独立答案")
                && input.contains("用叭收尾")
        );
        let mut obj = json!({});
        for key in &EVENTS[..BATCH] {
            obj[*key] = json!({"lines":["歇歇吧","去休息呀"],"quiet":true});
        }
        Ok(obj.to_string())
    })
    .unwrap();
    assert_eq!(p.events["work_fatigue"].probability, Some(0));
    assert_eq!(p.events["pet_head"].probability, None);
    assert!(p.valid());
}

#[test]
fn sparse_material_and_bad_results() {
    let mut calls = 0;
    let (_, report) = run("测试", "目标：嗯", "", "", |_, _| {
        calls += 1;
        Ok(if calls == 1 {
            r#"{"rules":[]}"#
        } else {
            PROFILE
        }
        .into())
    })
    .unwrap();
    assert_eq!(calls, 2);
    assert!(report.contains("未做模拟"));
    assert!(run("测试", "目标：嗯", "", "", |_, _| Ok("{}".into())).is_err());
    assert!(run("测试", "上下文：无回复", "", "", |_, _| panic!()).is_err());
    assert_eq!(turns("上下文：前一天\n\n目标：今天")[0].0, "");
}
