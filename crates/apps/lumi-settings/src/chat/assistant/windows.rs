//! 只向管理管道请求已审核的窗口能力。候选、回执与模型上下文隔离。
use super::*;
fn present(name: &str, result: &Value) -> Result<Value, String> {
    let list = result["windows"].as_array().ok_or("插件宿主版本不兼容")?;
    if list.is_empty() {
        return Err("没有匹配的可用插件窗口，请在扩展中心检查安装和启用状态。".into());
    }
    if name.is_empty() || list.len() != 1 {
        let labels = list
            .iter()
            .map(|w| {
                format!(
                    "{}（{}）",
                    w["name"].as_str().unwrap_or_default(),
                    w["id"].as_str().unwrap_or_default()
                )
            })
            .collect::<Vec<_>>();
        return Ok(
            json!({"text":format!("请说「打开」加插件标识来选择窗口。\n{}",labels.join("\n"))}),
        );
    }
    let w = &list[0];
    let id = w["id"]
        .as_str()
        .filter(|x| lumi_sdk::valid_id(x))
        .ok_or("无效插件")?;
    let label = w["name"].as_str().ok_or("缺少名称")?;
    let version = w["version"].as_str().ok_or("缺少版本")?;
    if (name != label && name != id) || !w["ticket"].is_string() {
        return Err("插件已变化，请重新选择".into());
    }
    Ok(
        json!({"text":format!("打开「{label}」的独立窗口？\n{id} · {version}。仅启动该窗口，不向插件发送聊天或记忆。"),"window":w,"confirm":true}),
    )
}
pub(super) fn request(name: &str, v: &Value) -> Result<Value, String> {
    let (cfg, profile) = load()?;
    if !cfg.plugins.enabled {
        return Err("插件功能已关闭。".into());
    }
    if v["confirmed"] == true {
        let w = &v["window"];
        if v["owner"] != profile.route.id || (w["name"] != name && w["id"] != name) {
            return Err("人格或插件已变更，请重新预览".into());
        }
        let result = crate::extensions::request(
            "assistant_open",
            json!({"id":w["id"],"version":w["version"],"ticket":w["ticket"]}),
        )
        .map_err(|_| "打开结果未确认，请检查窗口和插件状态后重新选择。")?;
        return if result["queued"] == true {
            Ok(
                json!({"text":format!("已请求打开「{}」，请在插件窗口中继续。",w["name"].as_str().unwrap_or_default())}),
            )
        } else {
            Err("插件未能接收打开请求。".into())
        };
    }
    let result = crate::extensions::request("assistant_windows", json!({"name":name}))
        .map_err(|_| "无法获取可用插件窗口，请检查宿主是否运行并使用相同版本。")?;
    let mut preview = present(name, &result)?;
    preview["owner"] = json!(profile.route.id);
    Ok(preview)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ambiguous_plugins_cannot_be_confirmed() {
        let p = json!({"name":"星语","id":"tarot","ticket":"token","version":"1"});
        assert!(present("星语", &json!({"windows":[p,p]})).unwrap()["confirm"].is_null());
        assert_eq!(
            present("星语", &json!({"windows":[p]})).unwrap()["confirm"],
            true
        );
        assert!(present("另一插件", &json!({"windows":[p]})).is_err());
    }
}
