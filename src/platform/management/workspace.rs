//! 只展示服务端当前环境内可见的系统与接口；不以目录或角色代替保存时的核权。
mod changes;
mod drafts;

use super::{
    super::{model::PlatformProfile, serialize, session, transport},
    http,
    model::{Authority, Page, SystemView},
    query_model::{Attention, Draft, DraftPage},
};
use crate::{
    Runtime,
    interface::request::Management,
    output::{Failure, Result, invalid},
};
use serde::Serialize;
use serde_json::Value;

// 完整 Failure 含恢复动作，较大；工作区同步校验只在失败时分配，跨回平台入口再还原。
pub(super) struct CheckFailure(Box<Failure>);
type Checked<T> = std::result::Result<T, CheckFailure>;
impl From<Failure> for CheckFailure {
    fn from(error: Failure) -> Self {
        Self(Box::new(error))
    }
}
impl From<CheckFailure> for Failure {
    fn from(error: CheckFailure) -> Self {
        *error.0
    }
}

fn segment(s: &str, max: usize) -> bool {
    s.len() <= max
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub(super) fn system_id(value: &str, environment: &str) -> Checked<String> {
    let (code, env) = value.split_once(':').unwrap_or((value, environment));
    if !segment(code, 80) || !segment(env, 20) {
        return Err(scope_error("系统标识格式不正确，应为系统编码或「系统编码:环境」。").into());
    }
    if env != environment {
        return Err(scope_error("系统标识中的环境与当前管理登录环境不同。").into());
    }
    Ok(format!("{code}:{env}"))
}

fn scope_error(message: &'static str) -> Failure {
    Failure::new("MANAGEMENT_SCOPE_MISMATCH", 2, message).with_hint(
        "用 dt-cli manage workspace --profile <原管理账号> 核对环境，沿用返回的系统标识。",
    )
}

pub(super) fn draft_id(value: &str, environment: &str) -> Checked<()> {
    if !value.split_once(':').is_some_and(|(id, env)| {
        env == environment
            && id
                .parse::<i64>()
                .is_ok_and(|v| v > 0 && v.to_string() == id)
    }) {
        return Err(scope_error("--id 应为当前管理环境的草稿编号，例如测试环境的 42:stg。")
            .with_hint("用 dt-cli manage workspace --system <系统> --profile <原管理账号> 查看草稿编号。")
            .into());
    }
    Ok(())
}

pub(super) fn check_draft(
    draft: &Draft,
    environment: &str,
    system: Option<&str>,
    id: Option<&str>,
) -> Checked<()> {
    let scoped = system_id(&draft.contract.system_id, environment)?;
    if !segment(&draft.contract.system_id, 80)
        || draft.contract.environment != environment
        || draft.api_id == 0
        || draft.revision == 0
        || draft.system_environment_id != scoped
        || system.is_some_and(|v| system_id(v, environment).ok().as_ref() != Some(&scoped))
        || id.is_some_and(|v| v != format!("{}:{environment}", draft.api_id))
    {
        return Err(scope_error("返回的草稿与目标范围不一致，或缺少有效编号、修订号。")
            .with_hint("用 dt-cli manage workspace --system <系统> 核对原草稿编号和环境；仍不一致请联系管理员。")
            .into());
    }
    Ok(())
}

pub(super) fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn unsupported() -> Failure {
    let mut failure = Failure::new(
        "MANAGEMENT_FEATURE_UNAVAILABLE",
        6,
        "服务端没有返回维护身份或可编辑状态，未推断权限。",
    );
    failure.hint =
        "请用 dt-cli manage capabilities 核对当前管理服务是否支持 draft-save 和 system-settings。";
    failure
}

/// 不在工作区输出系统路由、认证、来源或模板。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct System {
    id: String,
    title: String,
    authority: Authority,
    enabled: bool,
    timeout_millis: u32,
    configuration_digest: String,
    settings_editable: bool,
    settings_hint: &'static str,
    #[serde(skip)]
    api_service_id: u64,
}
impl System {
    fn checked(view: SystemView, environment: &str, expected: Option<&str>) -> Checked<Self> {
        let config = view.configuration;
        if view.api_service_id == 0
            || config.environment != environment
            || !segment(&config.system_id, 80)
            || view.id != format!("{}:{environment}", config.system_id)
            || expected.is_some_and(|id| id != view.id)
            || !digest(&view.configuration_digest)
        {
            return Err(crate::http::protocol().into());
        }
        let settings_editable = view.settings_editable.ok_or_else(unsupported)?;
        Ok(Self {
            id: view.id,
            title: config.title,
            authority: view.authority.ok_or_else(unsupported)?,
            enabled: config.enabled,
            timeout_millis: config.route.timeout_millis,
            configuration_digest: view.configuration_digest,
            settings_editable,
            settings_hint: if settings_editable {
                "用 dt-cli manage settings update --system <系统> --timeout-ms <毫秒> 预览。保存时将重新核对发布记录和权限。"
            } else {
                "系统已有发布记录，调整超时需联系负责人走正式变更与发布流程。"
            },
            api_service_id: view.api_service_id,
        })
    }
}

/// 单页只给定位接口和选择下一步所需字段。详情仍用 manage drafts --id。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Summary<'a> {
    id: String,
    operation_id: &'a str,
    title: &'a str,
    method: &'static str,
    path: &'a str,
    revision: u64,
    published_version: u64,
    change_state: &'a str,
    issues: usize,
}

impl<'a> From<&'a Draft> for Summary<'a> {
    fn from(draft: &'a Draft) -> Self {
        let c = &draft.contract;
        Self {
            id: format!("{}:{}", draft.api_id, c.environment),
            operation_id: &c.operation_id,
            title: &c.title,
            method: c.method.text(),
            path: &c.path,
            revision: draft.revision,
            published_version: draft.published_version,
            change_state: &draft.change_state,
            issues: draft.issues.len(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Workspace<'a, T> {
    view: &'static str,
    environment: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<&'a System>,
    #[serde(flatten)]
    results: Page<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attention: Option<Attention>,
    next_action: &'static str,
    hint: &'static str,
}

struct Access<'a> {
    profile: &'a PlatformProfile,
    name: &'a str,
    token: &'a str,
}

impl Access<'_> {
    fn url(&self, endpoint: &str) -> String {
        format!("{}/platform/management/{endpoint}", self.profile.origin)
    }
    fn get(&self, endpoint: &str) -> Checked<reqwest::RequestBuilder> {
        Ok(transport::client()?
            .get(self.url(endpoint))
            .bearer_auth(self.token))
    }
    async fn systems(&self, page: u32) -> Result<Value> {
        let result: Page<SystemView> = http::request(
            self.get("systems")?
                .query(&[("page", page), ("pageSize", 20)]),
        )
        .await?;
        if page != result.page || result.page_size != 20 || result.items.len() > 20 {
            return Err(crate::http::protocol());
        }
        let environment = &self.profile.environment;
        let systems = result
            .items
            .into_iter()
            .map(|v| System::checked(v, environment, None))
            .collect::<Checked<Vec<_>>>()?;
        let (next_action, hint) = if result.total == 0 {
            (
                "VERIFY_MANAGEMENT_SCOPE",
                "当前环境没有可维护系统。核对管理账号和环境，联系平台管理员确认具体系统的委派。",
            )
        } else if systems.is_empty() {
            ("SELECT_PAGE", "本页为空，请用 --page 1 返回第一页。")
        } else {
            (
                "SELECT_SYSTEM",
                "用 dt-cli manage workspace --system <系统编码> 查看接口和设置；接口写入由服务端按当前系统、环境、操作和身份核权。",
            )
        };
        serialize(Workspace {
            view: "SYSTEMS",
            environment,
            system: None,
            results: Page {
                items: systems,
                total: result.total,
                page,
                page_size: 20,
            },
            attention: None,
            next_action,
            hint,
        })
    }
    async fn draft(&self, system: &System, id: &str) -> Result<Draft> {
        let draft: Draft = http::request(self.get(&format!("drafts/{id}"))?).await?;
        check_draft(
            &draft,
            &self.profile.environment,
            Some(&system.id),
            Some(id),
        )?;
        Ok(draft)
    }
    async fn drafts(&self, system: &System, query: Option<&str>, page: u32) -> Result<Value> {
        let mut request = self
            .get("drafts")?
            .query(&[("systemEnvironmentId", &system.id)])
            .query(&[("page", page), ("pageSize", 20)]);
        if let Some(query) = query {
            request = request.query(&[("q", query)]);
        }
        let result: DraftPage = http::request(request).await?;
        if result.page != page || result.page_size != 20 || result.items.len() > 20 {
            return Err(crate::http::protocol());
        }
        let environment = &self.profile.environment;
        for draft in &result.items {
            check_draft(draft, environment, Some(&system.id), None)?;
        }
        serialize(Workspace {
            view: "DRAFTS",
            environment,
            system: Some(system),
            results: Page {
                items: result.items.iter().map(Summary::from).collect(),
                total: result.total,
                page,
                page_size: 20,
            },
            attention: Some(result.attention),
            next_action: "REVIEW_SYSTEM",
            hint: if result.items.is_empty() && result.total > 0 {
                "本页没有草稿，请保留原系统和检索条件，改用 --page 1。"
            } else if result.items.is_empty() && query.is_some() {
                "当前系统没有符合条件的草稿。请核对关键词，或移除 --query 查看全部草稿。"
            } else if result.items.is_empty() {
                "当前系统没有可见草稿。核对系统和环境后，用 dt-cli manage drafts put --help 查看新建用法。"
            } else {
                "用 dt-cli manage drafts export --help 查看导出用法，dt-cli manage drafts put --help 查看新建或编辑用法。保存草稿不发布、不授权。"
            },
        })
    }
}

pub(super) async fn execute(
    rt: &Runtime,
    profile: &PlatformProfile,
    name: &str,
    options: &Management,
) -> Result<Value> {
    let env = &profile.environment;
    let id = options
        .system
        .as_deref()
        .map(|s| system_id(s, env))
        .transpose()?;
    if let Some(value) = options.id.as_deref() {
        draft_id(value, env)?;
    }
    if options.query.as_deref().is_some_and(|q| {
        q.trim().is_empty() || q.encode_utf16().count() > 200 || q.chars().any(char::is_control)
    }) {
        return Err(Failure::new(
            "MANAGEMENT_INPUT_INVALID",
            2,
            "--query 需要非空关键词，不含控制字符，长度上限 200（部分表情按两位计）。",
        )
        .with_hint("缩短关键词，或移除 --query 查看当前系统的全部草稿。"));
    }
    if options.confirmation.as_deref().is_some_and(|d| !digest(d)) {
        return Err(Failure::new(
            "MANAGEMENT_INPUT_INVALID",
            2,
            "--confirm 需要 64 位小写十六进制摘要。",
        ).with_hint("去掉 --confirm 重新预览，人工核对后使用本次的 confirmationDigest；不要自行生成或沿用旧摘要。"));
    }
    if options
        .timeout_millis
        .is_some_and(|ms| !(100..=120000).contains(&ms))
    {
        return Err(Failure::new(
            "MANAGEMENT_INPUT_INVALID",
            2,
            "--timeout-ms 应为 100 到 120000 的整数，单位毫秒。",
        )
        .with_hint("例如 3 秒写作 --timeout-ms 3000。去掉 --confirm 先预览。"));
    }
    let credential = session::access(rt, profile).await?;
    let access = Access {
        profile,
        name,
        token: &credential.access_token,
    };
    let page = options.page.unwrap_or(1);
    if options.action == "workspace" && id.is_none() {
        return access.systems(page).await;
    }
    let id = id.ok_or_else(invalid)?;
    let view = http::request(access.get(&format!("systems/{id}"))?).await?;
    let system = System::checked(view, env, Some(&id))?;
    match options.action {
        "workspace" => access.drafts(&system, options.query.as_deref(), page).await,
        "settings-show" => serialize(system),
        "settings-update" => changes::settings(&access, &system, options).await,
        "draft-export" => {
            let draft = access
                .draft(&system, options.id.as_deref().ok_or_else(invalid)?)
                .await?;
            drafts::export(draft, options.output.as_deref().ok_or_else(invalid)?)
                .map_err(Failure::from)
        }
        "draft-put" => changes::put_draft(&access, &system, options).await,
        _ => Err(invalid()),
    }
}
