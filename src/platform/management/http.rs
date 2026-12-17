//! 管理协议独立错误贯通，业务请求继续使用原传输规则。
use crate::output::{Failure, Result};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RemoteError {
    /// 服务端稳定错误代码。
    pub code: String,
    /// 安全说明；不渲染未知服务器原文。
    pub message: Option<String>,
    /// 失败阶段。
    pub stage: Option<String>,
    /// 关联标识。
    pub trace_id: Option<String>,
    /// 原计划编号。
    pub plan_id: Option<String>,
    /// 原请求编号。
    pub request_id: Option<String>,
    /// 安全恢复动作。
    pub next_action: Option<String>,
}

pub(super) async fn request<T: DeserializeOwned>(request: reqwest::RequestBuilder) -> Result<T> {
    let mut response = request
        .send()
        .await
        .map_err(|_| super::super::transport::network())?;
    let status = response.status();
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| super::super::transport::network())?
    {
        if bytes.len() + chunk.len() > 3145728 {
            return Err(crate::http::protocol());
        }
        bytes.extend_from_slice(&chunk);
    }
    if status.is_success() {
        return serde_json::from_slice(&bytes).map_err(|_| crate::http::protocol());
    }
    let error: RemoteError = serde_json::from_slice(&bytes).map_err(|_| crate::http::protocol())?;
    let (code, exit, message) = match error.code.as_str() {
        "AUTH_REQUIRED" | "ACCESS_TOKEN_EXPIRED" => (
            "AUTH_REQUIRED",
            4,
            "管理会话已失效，请沿用原环境重新执行 dt-cli manage login。",
        ),
        "AUTH_DENIED" | "PLATFORM_ROLE_REQUIRED" => (
            "AUTH_DENIED",
            4,
            "当前身份没有这项管理权限。请核对登录环境和系统委派；维护人不能发布、授权或删除接口。",
        ),
        "SYSTEM_NOT_FOUND" => (
            "SYSTEM_NOT_FOUND",
            4,
            "该系统不存在或不在当前环境的可维护范围内。",
        ),
        "DRAFT_NOT_FOUND" => (
            "DRAFT_NOT_FOUND",
            4,
            "草稿不存在或不在当前系统的可维护范围内。",
        ),
        "SYSTEM_SETTINGS_REQUIRE_RELEASE" => {
            return Err(with_details(
                release_required(),
                status.as_u16(),
                &error,
                Some("COORDINATE_RELEASE"),
            ));
        }
        "SYSTEM_CONFIGURATION_CHANGED" => (
            "SYSTEM_CONFIGURATION_CHANGED",
            2,
            "系统配置已变化，未保存。请重新查看设置并核对变更。",
        ),
        "MAINTAINER_CHANGED" => (
            "MAINTAINER_CHANGED",
            4,
            "系统维护权限已变化，请先重新核对维护范围。",
        ),
        "DRAFT_CHANGED" => {
            return Err(with_details(
                draft_changed(),
                status.as_u16(),
                &error,
                Some("REVIEW_DRAFT"),
            ));
        }
        "DRAFT_DELETED" => ("DRAFT_DELETED", 2, "该草稿已删除，不会恢复或覆盖。"),
        "DRAFT_REVIEW_REQUIRED" => (
            "DRAFT_REVIEW_REQUIRED",
            2,
            "该接口的历史示例或字段需要负责人核对，平台未返回原文。",
        ),
        "OPERATION_ID_TAKEN" => (
            "OPERATION_ID_TAKEN",
            2,
            "接口标识已被占用，请先核对原登记。",
        ),
        "PLAN_DIGEST_MISMATCH" => (
            "PLAN_DIGEST_MISMATCH",
            2,
            "核对摘要不符，请重新读取原计划。",
        ),
        "PLAN_EXPIRED" => ("PLAN_EXPIRED", 2, "计划已过期，请生成并核对新计划。"),
        "PLAN_PRECONDITION_CHANGED" | "PLAN_VERSION_CHANGED" => (
            "PLAN_PRECONDITION_CHANGED",
            2,
            "原计划前提已变化，整批未应用。",
        ),
        "PLAN_NOT_READY" | "BATCH_NOT_READY" => ("PLAN_NOT_READY", 2, "计划仍有配置缺项，未应用。"),
        "EXECUTION_REQUEST_CONFLICT" => (
            "EXECUTION_REQUEST_CONFLICT",
            2,
            "执行请求号已绑定，请回读原记录。",
        ),
        "EXECUTION_LEASE_CHANGED" => (
            "EXECUTION_LEASE_CHANGED",
            5,
            "执行资格已变化，请回读原计划。",
        ),
        "MANAGEMENT_SECRET_FORBIDDEN" => (
            "MANAGEMENT_SECRET_FORBIDDEN",
            2,
            "管理请求不能包含认证凭证。",
        ),
        "MANAGEMENT_INPUT_INVALID" | "INVALID_ARGUMENT" => (
            "MANAGEMENT_INPUT_INVALID",
            2,
            "管理输入有未知字段或无效内容。",
        ),
        "SOURCE_NOT_ALLOWED" => (
            "SOURCE_NOT_ALLOWED",
            2,
            "文档或引用地址不符合该系统的来源限制，未生成计划。",
        ),
        "SOURCE_TOO_LARGE" => ("SOURCE_TOO_LARGE", 2, "单份来源文档超过 2 MiB。"),
        "SOURCE_SELECTION_AMBIGUOUS" | "OPERATION_IDENTITY_AMBIGUOUS" => (
            "SOURCE_SELECTION_AMBIGUOUS",
            2,
            "所选方法路径缺失或不唯一，请明确选择。",
        ),
        "SOURCE_UNAVAILABLE" | "PLAN_STORAGE_UNAVAILABLE" | "DEPENDENCY_UNAVAILABLE" => {
            ("DEPENDENCY_UNAVAILABLE", 5, "管理服务的依赖暂不可用。")
        }
        "ALIAS_ALREADY_EXISTS" => (
            "ALIAS_ALREADY_EXISTS",
            2,
            "同系统环境的别名已经占用，请明确选择另一别名。",
        ),
        "GRANT_RECONFIRMATION_REQUIRED" => (
            "GRANT_RECONFIRMATION_REQUIRED",
            2,
            "授权范围变化，须重新明确授权。",
        ),
        _ => (
            "MANAGEMENT_PROTOCOL_ERROR",
            6,
            "客户端无法识别管理服务返回的错误。",
        ),
    };
    let mut failure = Failure::new(code, exit, message);
    let next = match code {
        "AUTH_REQUIRED" => Some((
            "LOGIN_MANAGEMENT",
            "用 dt-cli manage login --profile <原管理账号> --environment <原环境> 重新登录。",
        )),
        "AUTH_DENIED" | "MAINTAINER_CHANGED" | "SYSTEM_NOT_FOUND" | "DRAFT_NOT_FOUND" => Some((
            "VERIFY_MANAGEMENT_SCOPE",
            "请用 dt-cli manage workspace 核对范围。如缺少系统，请联系平台管理员核对委派。",
        )),
        "SYSTEM_CONFIGURATION_CHANGED" => Some((
            "REVIEW_SETTINGS",
            "用 dt-cli manage settings show --system <系统> 查看现值。去掉 --confirm 重新预览，不要沿用旧摘要。",
        )),
        "SOURCE_NOT_ALLOWED" => Some((
            "REVIEW_SOURCE",
            "用 dt-cli manage systems --id <系统> 核对 sourceUrl、引用地址和 allowedOrigins。也可用已核实的 FILE 文档生成计划。",
        )),
        "SOURCE_TOO_LARGE" => Some((
            "REVIEW_SOURCE",
            "保留本次所选路径及完整依赖模型，缩小文档后重新生成计划。",
        )),
        "DRAFT_REVIEW_REQUIRED" => Some((
            "REVIEW_DRAFT",
            "请系统负责人核对历史定义中的敏感内容，修正后重新读取。",
        )),
        "DRAFT_DELETED" | "OPERATION_ID_TAKEN" => Some((
            "REVIEW_DRAFT",
            "用 dt-cli manage workspace --system <系统> --query <接口标识> 核对原登记。不要直接改修订号或换编号重发。",
        )),
        _ => None,
    };
    failure.hint = match (next, code) {
        (Some((_, hint)), _) => hint,
        (_, "MANAGEMENT_PROTOCOL_ERROR") => {
            "用 dt-cli manage capabilities 核对服务能力和版本。若有 traceId，请交给管理员核查。"
        }
        (_, "DEPENDENCY_UNAVAILABLE") => {
            "核对服务状态。如涉及保存或应用计划，请先回读原记录，不要重复提交。"
        }
        (_, "MANAGEMENT_SECRET_FORBIDDEN") => "去掉令牌、密钥和认证头，只保留字段定义或占位符。",
        (_, "MANAGEMENT_INPUT_INVALID") => {
            "用 dt-cli manage --help 核对命令参数；编辑草稿时以导出文件为准。"
        }
        _ => failure.hint,
    };
    Err(with_details(
        failure,
        status.as_u16(),
        &error,
        next.map(|(action, _)| action),
    ))
}

pub(super) fn draft_changed() -> Failure {
    Failure::new("DRAFT_CHANGED", 2, "草稿修订已变化，未保存。")
        .with_hint("用 dt-cli manage drafts export --system <系统> --id <编号:环境> --output <新文件> 导出最新草稿。合并修改后重新预览，不要只替换 expectedRevision。")
}

pub(super) fn release_required() -> Failure {
    let mut failure = Failure::new(
        "SYSTEM_SETTINGS_REQUIRE_RELEASE",
        2,
        "该系统已有发布记录，快捷入口不支持调整超时，未保存。",
    );
    failure.hint = "用 dt-cli manage settings show --system <系统> 核对现值。如需改动，请走正式变更与发布流程。";
    failure.details = Some(Box::new(crate::output::Details {
        next_action: Some("COORDINATE_RELEASE".into()),
        ..Default::default()
    }));
    failure
}

fn with_details(
    mut failure: Failure,
    status: u16,
    error: &RemoteError,
    next: Option<&str>,
) -> Failure {
    let mut fields = super::super::errors::details(
        status,
        Some(&error.code),
        error.stage.as_deref(),
        error.trace_id.as_deref(),
    );
    fields.plan_id = super::super::errors::trace(error.plan_id.as_deref());
    fields.request_id = super::super::errors::trace(error.request_id.as_deref());
    fields.next_action = next.map(str::to_owned);
    failure.trace_id = fields.trace_id.clone();
    failure.details = Some(Box::new(fields));
    failure
}
