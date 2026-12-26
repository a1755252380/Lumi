use super::super::{BATCH, EVENTS, next_batch};
use super::*;

#[test]
fn first_merge_failure_resumes_at_step_16_of_26() {
    let prepared = || {
        let mut part = partition("");
        part.training = (0..685)
            .map(|i| (format!("提问{i}"), vec!["好".repeat(26)]))
            .collect();
        part.starts = (0..685).step_by(43).collect();
        part.probes = (0..32)
            .map(|i| (format!("验证{i}"), vec!["本地答案".into()]))
            .collect();
        Some(part)
    };
    let mut cache = Checkpoint {
        prepared: prepared(),
        ..Default::default()
    };
    let rule = r#"{"rules":[{"layer":"语言","rule":"叠字","support":[1]}]}"#;
    let error = cache
        .resume(
            "测试",
            "模拟样本",
            "",
            "",
            |_, _, _| Ok(()),
            |system, _, _| {
                if system == EXTRACT {
                    return Ok(rule.into());
                }
                assert_eq!(system, batches::MERGE);
                Err("HTTP 400".into())
            },
        )
        .unwrap_err();
    assert!(
        error.contains("HTTP 400") && error.contains("16/26"),
        "{error}"
    );

    cache.prepared = prepared();
    let mut remaining = Vec::new();
    let error = cache
        .resume(
            "测试",
            "模拟样本",
            "",
            "",
            |step, _, _| {
                remaining.push(step);
                Ok(())
            },
            |system, data, _| {
                assert_ne!(system, EXTRACT);
                assert!(system.contains("JSON"));
                if system == batches::MERGE {
                    let input: Value = serde_json::from_str(data).unwrap();
                    let ids: Vec<_> = (1..=input["候选"].as_array().unwrap().len()).collect();
                    Ok(json!({"rules":[{"layer":"语言","rule":"叠字","support":ids}]}).to_string())
                } else if system.contains("replies") {
                    Ok(json!({"replies":["少答了"]}).to_string())
                } else {
                    Ok(PROFILE.into())
                }
            },
        )
        .unwrap_err();
    assert!(
        error.contains("22/26") && error.contains("收到 1 条"),
        "{error}"
    );
    assert_eq!(remaining, [16, 17, 18, 19, 20, 21, 22, 22]);

    cache.prepared = prepared();
    let mut attempts = 0;
    let (_, report) = cache
        .resume(
            "测试",
            "模拟样本",
            "",
            "",
            |step, total, _| {
                assert!((22..26).contains(&step));
                assert_eq!(total, 26);
                Ok(())
            },
            |system, data, _| {
                assert!(system.contains("全部 8 题") && system.contains("第8题的回答"));
                assert!(!data.contains("本地答案"));
                let input: Value = serde_json::from_str(data).unwrap();
                let questions = input["问题"].as_object().unwrap();
                assert_eq!(questions.len(), 8);
                attempts += 1;
                if attempts == 1 {
                    return Ok(json!({"replies":[]}).to_string());
                }
                Ok(json!({"replies":questions}).to_string())
            },
        )
        .unwrap();
    assert_eq!(attempts, 5);
    assert!(report.contains("问题 · 验证31\n模拟 · 验证31"));
}

#[test]
fn blind_reply_ids_must_match_the_whole_batch() {
    let value = json!({"replies":{"2":"乙","1":"甲\n好"}});
    assert_eq!(blind_replies(&value, 2).unwrap(), ["甲\n好", "乙"]);
    for bad in [
        json!({"1":"甲","3":"乙"}),
        json!(["甲", " "]),
        json!(["甲", "乙", "丙"]),
        json!({"1":"甲","2":null}),
        json!("甲乙"),
    ] {
        assert!(blind_replies(&json!({"replies":bad}), 2).is_err());
    }
}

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
                    Ok(r#"{"rules":[{"layer":"语言","rule":"短句","support":[1]}]}"#.into())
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
fn deepseek_recovers_from_truncation_and_invalid_evidence() {
    let mut cache = Checkpoint::default();
    cache.scope.2 = "https://api.deepseek.com/v1/".into();
    let mut calls = Vec::new();
    let (_, report) = cache
        .resume(
            "测试",
            "目标：第一句\n\n目标：第二句",
            "",
            "",
            |_, _, _| Ok(()),
            |system, data, limit| {
                calls.push(limit);
                if system != EXTRACT {
                    return Ok(PROFILE.into());
                }
                assert!(data.contains("本批编号上限"));
                match calls.len() {
                    1 => Err("模型达到输出上限，结果被截断".into()),
                    2 => Ok(r#"{"rules":[{"layer":"语言","rule":"越界","support":[3]}]}"#.into()),
                    3 => Ok(r#"{"rules":[
                    {"layer":"语言","rule":"有效观察","support":[1,2]},
                    {"layer":"语言","rule":"坏反例","support":[1],"against":[3]},
                    {"layer":"语言","rule":"矛盾引用","support":[1],"against":[1]},
                    {"layer":"语言","rule":"格式错误","support":"1"}
                ]}"#
                    .into()),
                    _ => panic!("重复请求"),
                }
            },
        )
        .unwrap();
    assert_eq!(calls, [4096, 16384, 16384, 16384]);
    assert!(report.contains("有效观察") && report.contains("支持2轮"));
    assert!(!report.contains("坏反例") && !report.contains("矛盾引用"));
}

#[test]
fn large_import_finishes_after_second_batch_splits_and_retries() {
    let mut part = partition("");
    part.training = (0..685)
        .map(|i| {
            (
                format!("模拟提问{i}"),
                vec![format!("回复{i}{}", "好".repeat(70))],
            )
        })
        .collect();
    part.probes = (0..32)
        .map(|i| (format!("验证{i}"), vec!["本地答案".into()]))
        .collect();
    let mut cache = Checkpoint {
        prepared: Some(part),
        ..Default::default()
    };
    cache.scope.2 = "https://api.deepseek.com".into();
    let mut extracts = 0;
    let mut completed = 0;
    let mut blind = 0;
    let mut merged = 0;
    let (_, report) = cache
        .resume(
            "测试",
            "模拟样本",
            "",
            "",
            |_, _, _| Ok(()),
            |system, data, _| {
                // 模拟 JSON 模式的请求校验，不能依赖聊天内容碰巧包含关键词。
                if !system.to_ascii_lowercase().contains("json") {
                    return Err("HTTP 400：缺少 JSON 输出说明".into());
                }
                assert!(!data.contains("本地答案"));
                let input: Value = serde_json::from_str(data).unwrap();
                if system == EXTRACT {
                    extracts += 1;
                    let turns = input["对话"].as_array().unwrap();
                    assert_eq!(turns[0]["发言"][0]["编号"], 1);
                    assert!(
                        turns[0]["发言"][0]["目标"]
                            .as_str()
                            .unwrap()
                            .starts_with(&format!("回复{completed}好"))
                    );
                    match extracts {
                        2 | 3 => return Err("模型达到输出上限，结果被截断".into()),
                        4 => {
                            return Ok(
                                r#"{"rules":[{"layer":"语言","rule":"越界","support":[999]}]}"#
                                    .into(),
                            );
                        }
                        _ => completed += turns.len(),
                    }
                    Ok(r#"{"rules":[{"layer":"语言","rule":"喜欢叠字","support":[1]}]}"#.into())
                } else if system == batches::MERGE {
                    merged += 1;
                    let ids: Vec<_> = (1..=input["候选"].as_array().unwrap().len()).collect();
                    Ok(
                        json!({"rules":[{"layer":"语言","rule":"喜欢叠字","support":ids}]})
                            .to_string(),
                    )
                } else if system.contains("replies") {
                    blind += 1;
                    Ok(json!({"replies":vec!["模拟回答";8]}).to_string())
                } else {
                    Ok(PROFILE.into())
                }
            },
        )
        .unwrap();
    assert_eq!((completed, blind), (685, 4));
    assert!(merged > 1 && report.contains("喜欢叠字"));
    assert!(report.contains(&format!("支持{}轮", extracts - 3)));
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
            assert_eq!(id, 1);
            seen.push(
                input["对话"][0]["发言"][0]["目标"]
                    .as_str()
                    .unwrap()
                    .chars()
                    .next()
                    .unwrap(),
            );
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
    assert_eq!(seen, ['1', '2', '3', '4', '5', '6']);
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
    let mut attempts = 0;
    let bad = cache.resume(
        "名字",
        sample,
        "",
        "",
        |_, _, _| Ok(()),
        |_, _, _| {
            attempts += 1;
            Ok(r#"{"rules":[{"layer":"语言","rule":"越界","support":[2]}]}"#.into())
        },
    );
    assert_eq!(attempts, 2);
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

#[test]
fn next_batch_handles_quiet_empty_long_newlines_and_dedup() {
    let mut p = analyze("测试人格", "样本", |_, _| Ok(PROFILE.into())).unwrap();
    // 先填充第 1 批（0..8），确保进入第 2 批（8..16，包含“连续复制” clipboard_burst）。
    for &key in &EVENTS[..BATCH] {
        p.events.insert(
            key.into(),
            lumi_core::persona::Rule {
                lines: vec!["占位台词".into()],
                ..Default::default()
            },
        );
    }
    let updated = next_batch(p.clone(), |_, input| {
        let data: Value = serde_json::from_str(input).unwrap();
        let events = data["事件"].as_object().unwrap();
        assert!(events.contains_key("clipboard_burst"));
        Ok(json!({
            "events": {
                "poke_react": {"lines": ["戳我干嘛"], "quiet": true},
                "long_press_hold": {"lines": ["快放我下来呀！", "别晃啦哈哈"], "quiet": false},
                "clipboard_copy": {"quiet": true},
                "clipboard_burst": {"lines": [], "quiet": true},
                "network_offline": {"lines": ["断网啦\n快去检查一下路由器看看是不是又松掉了呢哈哈", "没网了|等会再试试", "多余第三条"], "quiet": false},
                "network_online": {"lines": ["回来啦", "终于连上啦"], "quiet": false},
                "cpu_warm": "电脑有点烫啦",
                "cpu_high": ["烫手啦", "烫手啦"]
            }
        })
        .to_string())
    })
    .unwrap();
    assert!(updated.valid());
    assert_eq!(updated.events.len(), BATCH * 2);
    assert_eq!(updated.events["clipboard_burst"].probability, Some(0));
    assert!(updated.events["clipboard_burst"].lines.is_empty());
    assert_eq!(updated.events["clipboard_copy"].probability, Some(0));
    assert_eq!(updated.events["poke_react"].probability, None);
    assert_eq!(updated.events["poke_react"].lines, ["戳我干嘛"]);
    assert_eq!(updated.events["cpu_warm"].lines, ["电脑有点烫啦"]);
    assert_eq!(updated.events["cpu_high"].lines, ["烫手啦"]);
    let offline = &updated.events["network_offline"].lines;
    assert_eq!(offline.len(), 2);
    assert!(offline.iter().all(|l| l.chars().count() <= 22 && !l.contains('\n') && !l.contains('|')));

    // 互动类受保护场景即便标了 quiet:true 也不能留空；禁用词全命中时应失败。
    let err_interactive = next_batch(p.clone(), |_, _| {
        Ok(json!({
            "poke_react": {"lines": [], "quiet": true},
            "long_press_hold": {"lines": ["放手"], "quiet": false},
            "clipboard_copy": {"lines": [], "quiet": true},
            "clipboard_burst": {"lines": [], "quiet": true},
            "network_offline": {"lines": ["断网了"], "quiet": false},
            "network_online": {"lines": ["连上了"], "quiet": false},
            "cpu_warm": {"lines": ["热了"], "quiet": false},
            "cpu_high": {"lines": ["太热了"], "quiet": false}
        })
        .to_string())
    })
    .unwrap_err();
    assert!(err_interactive.contains("轻戳"), "{err_interactive}");

    let err_forbidden = next_batch(p, |_, _| {
        Ok(json!({
            "poke_react": {"lines": ["别戳啦"], "quiet": false},
            "long_press_hold": {"lines": ["放手"], "quiet": false},
            "clipboard_copy": {"lines": ["主人我在呢", "作为AI我帮你"], "quiet": false},
            "clipboard_burst": {"lines": [], "quiet": true},
            "network_offline": {"lines": ["断网了"], "quiet": false},
            "network_online": {"lines": ["连上了"], "quiet": false},
            "cpu_warm": {"lines": ["热了"], "quiet": false},
            "cpu_high": {"lines": ["太热了"], "quiet": false}
        })
        .to_string())
    })
    .unwrap_err();
    assert!(err_forbidden.contains("复制"), "{err_forbidden}");
}

#[test]
fn skip_failed_batch_persists_without_prior_split_and_handles_empty_merge() {
    let sample = (1..=3)
        .map(|i| format!("目标：{i}{}", "长".repeat(2100)))
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut cache = Checkpoint::default();
    let err = cache
        .resume(
            "名字",
            &sample,
            "",
            "",
            |_, _, _| Ok(()),
            |sys, data, _| {
                if sys == EXTRACT && data.contains("2长") {
                    return Err("HTTP 500".into());
                }
                Ok(if sys == EXTRACT {
                    r#"{"rules":[]}"#
                } else {
                    PROFILE
                }
                .into())
            },
        )
        .unwrap_err();
    assert!(err.contains("HTTP 500"), "{err}");
    assert_eq!(cache.failed_kind, "extract");
    assert_eq!(cache.failed_batch, Some(1));
    assert!(!cache.can_split_batch, "单条消息批次不应标记可拆分");

    cache.skip_failed_batch(&sample).unwrap();
    let mut saw_batch_2 = false;
    let mut saw_merge = false;
    let (p, _) = cache
        .resume(
            "名字",
            &sample,
            "",
            "",
            |_, _, _| Ok(()),
            |sys, data, _| {
                if sys == EXTRACT && data.contains("2长") {
                    saw_batch_2 = true;
                }
                if sys == batches::MERGE {
                    saw_merge = true;
                }
                Ok(if sys == EXTRACT {
                    r#"{"rules":[]}"#
                } else {
                    PROFILE
                }
                .into())
            },
        )
        .unwrap();
    assert!(!saw_batch_2, "跳过批次后不应再次请求失败批次");
    assert!(!saw_merge, "所有提取批次均无规则时不应浪费空合并请求");
    assert!(p.valid());
}

#[test]
fn analyze_trims_overlong_catchphrase_and_address() {
    let long_phrase = "哈哈、嗯嗯、好呀、可以、真的吗、没事吧、晚安、收到、笑死我了";
    let long_addr = "亲爱的大学同学好朋友小伙伴你呀你呀你呀你呀你呀";
    let p = analyze("测试", "样本", |_, _| {
        Ok(json!({
            "identity": "轻松调侃",
            "address": long_addr,
            "catchphrase": long_phrase,
            "chat": "短句连发",
            "speech": 60,
            "initiative": 55,
            "expression": 70,
            "emoji": 40
        })
        .to_string())
    })
    .unwrap();
    assert!(p.address.len() <= 64 && p.catchphrase.len() <= 64);
    assert!(p.valid());
}
