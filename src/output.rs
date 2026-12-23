mod details;
mod partial;
mod recovery;
pub use details::{Cleanup, Details, RenameComparison};
pub(crate) use partial::{CredentialCleanup, Data as PartialData, LoginSave, Meta as PartialMeta};
pub use recovery::{Action as RecoveryAction, Recovery};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Serialize)]
pub struct Failure {
    /// 稳定客户端错误代码。
    pub code: &'static str,
    /// 稳定故障类别，与请求重发许可独立。
    pub category: &'static str,
    /// 客户端固定安全说明，不透传服务器原文。
    pub message: &'static str,
    /// 仅表示原请求可安全重发；未知写入为 false。
    pub retryable: bool,
    /// 固定安全处理提示。
    pub hint: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// 经过协议白名单验证的具名诊断字段，可空；堆存储以限制跨层错误栈占用。
    pub details: Option<Box<Details>>,
    #[serde(skip)]
    /// 原生命令退出码。
    pub exit: u8,
    #[serde(skip)]
    /// 绑定原本人、环境和记录的具名恢复动作，可空。
    pub recovery: Option<Recovery>,
    #[serde(skip)]
    /// 经字符与长度核验的关联号，可空。
    pub trace_id: Option<String>,
    /// 本次尚未交给传输层，或同一次可信 Gateway 回执确认未派发。
    /// 仅用于原记录的本地状态更新。
    #[serde(skip)]
    pub(crate) not_dispatched: bool,
    /// Records already retrieved when a bounded aggregation stops early.
    #[serde(skip)]
    pub(crate) partial_data: Option<Box<PartialData>>,
    /// Completeness metadata that must travel with `partial_data` in the same envelope.
    #[serde(skip)]
    pub(crate) partial_meta: Option<Box<PartialMeta>>,
}
impl Failure {
    pub fn new(code: &'static str, exit: u8, message: &'static str) -> Self {
        Self {
            code,
            details: None,
            exit,
            message,
            category: match exit {
                2 => "argument",
                3 | 4 | 8 => "auth",
                5 => "dependency",
                _ => "runtime",
            },
            retryable: false,
            hint: match exit {
                3 => {
                    "请沿用原任务身份和环境，执行 dt-cli login --profile <名称> --environment <原环境>。"
                }
                2 => "在原命令名后加 --help 核对用法，或用 dt-cli help 查看全部命令。",
                _ => "检查当前环境和平台会话；不要导入门户 token。",
            },
            recovery: None,
            trace_id: None,
            not_dispatched: false,
            partial_data: None,
            partial_meta: None,
        }
    }
    pub(crate) fn with_hint(mut self, hint: &'static str) -> Self {
        self.hint = hint;
        self
    }
    /// A failed envelope may still carry a partial result; data and meta stay together.
    pub(crate) fn with_partial(mut self, data: PartialData, meta: PartialMeta) -> Self {
        self.partial_data = Some(Box::new(data));
        self.partial_meta = Some(Box::new(meta));
        self
    }
}

pub type Result<T> = std::result::Result<T, Failure>;
pub fn invalid() -> Failure {
    Failure::new("INVALID_ARGUMENT", 2, "参数格式或组合不正确。")
}
pub fn storage() -> Failure {
    Failure::new(
        "CREDENTIAL_STORE_UNAVAILABLE",
        1,
        "本地凭证目录不可用或权限不安全；未继续执行。",
    )
}
/// 最终输出边界；动态 JSON 仅用于信封序列化，不作为业务模型。
pub fn envelope_result(op: &str, profile: Option<&str>, result: Result<Value>) -> (Value, u8) {
    match result {
        Ok(data) => (
            json!({"schemaVersion":crate::constants::protocol::ENVELOPE_SCHEMA,"operationId":op,"ok":true,"profile":profile,"data":data,"error":null,"meta":{}}),
            0,
        ),
        Err(error) => {
            let mut meta = error
                .partial_meta
                .as_deref()
                .map(|v| serde_json::to_value(v).expect("具名元数据序列化"))
                .unwrap_or_else(|| json!({}));
            meta["traceId"] = json!(error.trace_id);
            meta["recovery"] = json!(error.recovery);
            let data = error
                .partial_data
                .as_deref()
                .map(|v| serde_json::to_value(v).expect("具名结果序列化"))
                .unwrap_or(Value::Null);
            let code = error.exit;
            (
                json!({"schemaVersion":crate::constants::protocol::ENVELOPE_SCHEMA,"operationId":op,"ok":false,"profile":profile,"data":data,"error":error,"meta":meta}),
                code,
            )
        }
    }
}
pub fn render(v: &Value, table: bool) -> String {
    if !table {
        return serde_json::to_string(v).unwrap();
    }
    if v["operationId"] == "platform.manage.guide"
        && let Some(markdown) = v["data"]["markdown"].as_str()
    {
        return markdown.trim_end().to_owned();
    }
    if v["operationId"] == "platform.manage"
        && v["ok"] == true
        && let Some(rows) = workspace_table(&v["data"])
    {
        return rows;
    }
    // Preserve the full result, including errors and diagnostic scope, in human-readable rows.
    fn rows(v: &Value, prefix: &str, out: &mut String) {
        if let Some(obj) = v.as_object() {
            for (k, v) in obj {
                rows(
                    v,
                    &if prefix.is_empty() {
                        k.clone()
                    } else {
                        format!("{prefix}.{k}")
                    },
                    out,
                );
            }
        } else {
            out.push_str(&format!("{prefix}\t{v}\n"));
        }
    }
    let mut out = String::new();
    rows(v, "", &mut out);
    out
}

/// 工作区一行一个系统或接口，避免把整页草稿压成单行 JSON。动态文字仍经 JSON 转义。
fn workspace_table(data: &Value) -> Option<String> {
    use std::fmt::Write;
    let items = data.get("items")?.as_array()?;
    let mut rows = format!(
        "环境 {}\t第 {} 页\t共 {} 项\n",
        data["environment"], data["page"], data["total"]
    );
    let (header, columns): (&str, &[&str]) = match data["view"].as_str()? {
        "SYSTEMS" => (
            "系统\t名称\t维护身份\t已启用\t超时(ms)\t可快捷修改超时",
            &[
                "id",
                "title",
                "authority",
                "enabled",
                "timeoutMillis",
                "settingsEditable",
            ],
        ),
        "DRAFTS" => {
            let system = &data["system"];
            let a = &data["attention"];
            writeln!(
                rows,
                "{} {}\t{}\t超时 {} ms\t可快捷修改超时 {}",
                system["id"],
                system["title"],
                system["authority"],
                system["timeoutMillis"],
                system["settingsEditable"]
            )
            .ok()?;
            writeln!(
                rows,
                "全系统：未发布 {}\t新增 {}\t待核对 {}\t来源缺失 {}",
                a["unpublishedCount"], a["newCount"], a["conflictCount"], a["missingCount"]
            )
            .ok()?;
            (
                "草稿编号\t接口标识\t名称\t方法\t路径\t修订\t发布版本\t来源状态\t问题数",
                &[
                    "id",
                    "operationId",
                    "title",
                    "method",
                    "path",
                    "revision",
                    "publishedVersion",
                    "changeState",
                    "issues",
                ],
            )
        }
        _ => return None,
    };
    writeln!(rows, "{header}").ok()?;
    for item in items {
        writeln!(
            rows,
            "{}",
            columns
                .iter()
                .map(|key| item[*key].to_string())
                .collect::<Vec<_>>()
                .join("\t")
        )
        .ok()?;
    }
    rows.push_str(data["hint"].as_str()?);
    Some(rows)
}

#[cfg(test)]
mod tests;
