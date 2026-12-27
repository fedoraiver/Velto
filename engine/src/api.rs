//! One operation type defines dispatch, CLI arguments, the GUI palette and MCP tools.
use crate::i18n::tr;
use schemars::{JsonSchema, generate::SchemaSettings};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    #[schemars(description = tr(
        "列出所有客户端共用的命令及其参数的 JSON Schema。",
        "List all commands and their JSON input schemas. All clients share this catalog.",
    ))]
    Describe {},
    #[schemars(description = tr(
        "获取版本号、原文、诊断信息、上次有效的工程和当前播放状态。",
        "Get the revision, source text, diagnostics, last valid project, and transport state.",
    ))]
    Get {},
    #[schemars(description = tr(
        "获取最新 UTF-8 原文、版本号和诊断信息。编辑时请使用此版本号。",
        "Get the latest UTF-8 source text, revision, and diagnostics. Use this revision for edits.",
    ))]
    Source {},
    #[schemars(description = tr(
        "获取播放位置、循环设置、选中对象、音频状态和当前版本号。",
        "Get the playhead position, loop setting, selection, audio status, and current revision.",
    ))]
    Status {},
    #[schemars(description = tr(
        "始终返回 revision、status、settings、settings_file 和 settings_error。若 since 与 revision 相同，document 为 null，否则包含完整文档。",
        "Always return revision, status, settings, settings_file, and settings_error. If since matches revision, document is null. Otherwise it contains the full document.",
    ))]
    Sync { since: Option<u64> },
    #[schemars(description = tr(
        "校验 Velto 1 文本，不写入磁盘。",
        "Validate Velto 1 source text without writing to disk.",
    ))]
    Validate { source: String },
    #[schemars(description = tr(
        "用完整的 Velto 1 文本替换工程。校验通过且版本号一致时才保存。",
        "Replace the entire project with Velto 1 source text. Save only if the text is valid and the revision matches.",
    ))]
    Apply { revision: u64, source: String },
    #[schemars(description = tr(
        "替换原文中唯一匹配的文本。from 必须非空且只能出现一次。",
        "Replace an exact match in the source text. The 'from' string must be nonempty and occur exactly once.",
    ))]
    Replace {
        revision: u64,
        from: String,
        to: String,
    },
    #[schemars(description = tr(
        "设置速度，每分钟 20 至 400 个四分音符。",
        "Set the tempo in quarter notes per minute (20 to 400 BPM).",
    ))]
    SetTempo { revision: u64, tempo: f64 },
    #[schemars(description = tr(
        "按轨道 ID 设置一项或多项混音参数。增益 gain 以 dB 为单位，声像 pan 取 -1 至 1。",
        "Set one or more mix parameters by track ID. Gain is in dB and pan ranges from -1 to 1.",
    ))]
    SetTrack {
        revision: u64,
        track: String,
        mute: Option<bool>,
        solo: Option<bool>,
        gain: Option<f32>,
        pan: Option<f32>,
    },
    #[schemars(description = tr(
        "撤销最近一次通过接口保存的编辑。",
        "Undo the most recent edit saved through the API.",
    ))]
    Undo { revision: u64 },
    #[schemars(description = tr("重做上次撤销的编辑。", "Redo the last undone edit."))]
    Redo { revision: u64 },
    #[schemars(description = tr(
        "按 ID 选择轨道。提供片段 ID 可同时选中该轨道上的片段。",
        "Select a track by ID. Include a clip ID to select a clip on that track.",
    ))]
    Select { track: String, clip: Option<String> },
    #[schemars(description = tr(
        "从当前位置开始播放。已到工程末尾时从头播放。",
        "Play from the current position. At the end of the project, restart from the beginning.",
    ))]
    Play {},
    #[schemars(description = tr("暂停播放并保留当前位置。", "Pause playback at the current position."))]
    Pause {},
    #[schemars(description = tr("停止播放并返回开头。", "Stop playback and return to the start."))]
    Stop {},
    #[schemars(description = tr(
        "跳转到从 0 开始计数的指定拍位。每拍的时值由拍号分母决定。",
        "Seek to a zero-based beat position. The time signature's denominator defines the beat unit.",
    ))]
    Seek { beat: f64 },
    #[schemars(description = tr(
        "开启或关闭整个工程的循环播放。",
        "Enable or disable looping for the entire project.",
    ))]
    Loop { enabled: bool },
    #[schemars(description = tr(
        "获取当前应用设置，包括界面语言。",
        "Get the current app settings, including the interface language.",
    ))]
    GetSettings {},
    #[schemars(description = tr(
        "设置界面语言。en 表示英文，zh 表示中文。",
        "Set the interface language to English (en) or Chinese (zh).",
    ))]
    SetSettings { language: crate::i18n::Lang },
}

pub fn describe() -> Value {
    // Each tool is exported on its own, so it cannot reference the root schema's $defs.
    let schema = SchemaSettings::default()
        .with(|s| s.inline_subschemas = true)
        .into_generator()
        .into_root_schema_for::<Command>()
        .to_value();
    let tools = schema["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .map(|variant| {
            let mut args = variant.clone();
            let desc = args
                .as_object_mut()
                .unwrap()
                .remove("description")
                .unwrap_or_default();
            let op = args["properties"]
                .as_object_mut()
                .unwrap()
                .remove("op")
                .unwrap();
            args["required"]
                .as_array_mut()
                .unwrap()
                .retain(|key| key != "op");
            json!({"name":op["const"],"description":desc,"inputSchema":args})
        })
        .collect::<Vec<_>>();
    json!({"version":1, "tools":tools})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, with_lang};

    #[test]
    fn command_descriptions_follow_the_request_language() {
        let en = with_lang(Lang::En, describe);
        let zh = with_lang(Lang::Zh, describe);
        for (index, tool) in en["tools"].as_array().unwrap().iter().enumerate() {
            let localized = &zh["tools"][index];
            assert_eq!(tool["name"], localized["name"]);
            assert_eq!(tool["inputSchema"], localized["inputSchema"]);
            let has_han = |c: char| ('\u{4e00}'..='\u{9fff}').contains(&c);
            assert!(!tool["description"].as_str().unwrap().contains(has_han));
            assert!(localized["description"].as_str().unwrap().contains(has_han));
        }
    }

    #[test]
    fn every_schema_dispatches() {
        let manifest = describe();
        let tools = manifest["tools"].as_array().unwrap();
        let mut names = std::collections::HashSet::new();
        for tool in tools {
            let name = tool["name"].as_str().unwrap();
            assert!(names.insert(name));
            let description = tool["description"].as_str().unwrap();
            assert!(!description.is_empty());
            let args = &tool["inputSchema"];
            assert_eq!(args["additionalProperties"], false);
            assert!(args["properties"].get("op").is_none());
            let mut request = json!({"op":name});
            for key in args["required"].as_array().unwrap() {
                let k = key.as_str().unwrap();
                let property = &args["properties"][k];
                request[k] = match property["type"].as_str().unwrap() {
                    "string" => property["enum"]
                        .get(0)
                        .cloned()
                        .unwrap_or_else(|| json!("value")),
                    "boolean" => json!(true),
                    _ => json!(1),
                };
            }
            serde_json::from_value::<Command>(request).unwrap();
        }
        assert!(names.contains("set_tempo") && names.contains("describe"));
        assert!(names.contains("get_settings") && names.contains("set_settings"));
    }
}
