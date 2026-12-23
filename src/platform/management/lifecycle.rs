//! 单接口动作复用管理身份和已有计划执行/恢复链，不从本机推断负责人权限。
use super::{
    http,
    model::{Capabilities, Issue, Plan, PlanSnapshot},
    plans, workspace,
};
use crate::{
    Runtime,
    interface::request::Management,
    output::{Failure, Result, invalid},
    platform::{model::PlatformProfile, session, transport},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum Action {
    Publish,
    Enable,
    Disable,
    Offline,
    Resume,
    Delete,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum Channel {
    Internal,
    External,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Exposure {
    internal_enabled: bool,
    external_enabled: bool,
    suspended: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub system_environment_id: String,
    pub draft_id: String,
    pub operation_id: String,
    pub action: Action,
    pub channel: Option<Channel>,
    pub expected_revision: u64,
    pub expected_access_revision: u64,
    pub previous_version: u64,
    pub expected_version: u64,
    pub before: Exposure,
    pub after: Exposure,
    pub system_digest: String,
    pub issues: Vec<Issue>,
}

impl Snapshot {
    pub(super) fn valid(&self, environment: &str, state: &str) -> bool {
        if workspace::system_id(&self.system_environment_id, environment)
            .ok()
            .as_ref()
            != Some(&self.system_environment_id)
            || workspace::draft_id(&self.draft_id, environment).is_err()
            || self.expected_revision == 0
            || self.operation_id.trim().is_empty()
            || !workspace::digest(&self.system_digest)
            || matches!(self.action, Action::Enable | Action::Disable) != self.channel.is_some()
            || (state == "READY" && !self.issues.is_empty())
            || (state == "NOT_READY" && self.issues.is_empty())
        {
            return false;
        }
        let mut expected = self.before;
        match self.action {
            Action::Publish => (),
            Action::Enable | Action::Disable => {
                let enabled = self.action == Action::Enable;
                if enabled
                    && state == "READY"
                    && (self.previous_version == 0 || self.before.suspended)
                {
                    return false;
                }
                match self.channel {
                    Some(Channel::Internal) => expected.internal_enabled = enabled,
                    Some(Channel::External) => expected.external_enabled = enabled,
                    None => return false,
                }
            }
            Action::Offline | Action::Delete => {
                expected = Exposure {
                    internal_enabled: false,
                    external_enabled: false,
                    suspended: true,
                }
            }
            Action::Resume => expected.suspended = false,
        }
        expected == self.after
            && self
                .previous_version
                .checked_add(u64::from(self.action == Action::Publish))
                == Some(self.expected_version)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Request<'a> {
    system_environment_id: &'a str,
    action: Action,
    #[serde(skip_serializing_if = "Option::is_none")]
    channel: Option<Channel>,
}

#[derive(Serialize)]
pub(super) struct Preview {
    #[serde(flatten)]
    plan: Plan,
    hint: &'static str,
}

pub(super) async fn preview(
    rt: &Runtime,
    stored: &PlatformProfile,
    options: &Management,
) -> Result<Preview> {
    let system = workspace::system_id(
        options.system.as_deref().ok_or_else(invalid)?,
        &stored.environment,
    )?;
    let id = options.id.as_deref().ok_or_else(invalid)?;
    workspace::draft_id(id, &stored.environment)?;
    let action = match options.action {
        "draft-publish" => Action::Publish,
        "draft-enable" => Action::Enable,
        "draft-disable" => Action::Disable,
        "draft-offline" => Action::Offline,
        "draft-resume" => Action::Resume,
        "draft-delete" => Action::Delete,
        _ => return Err(invalid()),
    };
    let channel = match options.channel.as_deref() {
        None => None,
        Some("internal") => Some(Channel::Internal),
        Some("external") => Some(Channel::External),
        _ => return Err(invalid()),
    };
    if matches!(action, Action::Enable | Action::Disable) != channel.is_some() {
        return Err(invalid());
    }
    let token = session::access(rt, stored).await?;
    let client = transport::client()?;
    let base = format!("{}/platform/management", stored.origin);
    let capabilities: Capabilities = http::request(
        client
            .get(format!("{base}/capabilities"))
            .bearer_auth(&token.access_token),
    )
    .await?;
    if capabilities.environment != stored.environment
        || capabilities.actor_id != format!("EMPLOYEE:{}", stored.subject_id)
        || capabilities.protocol_version != 1
    {
        return Err(crate::http::protocol());
    }
    if !capabilities
        .operations
        .iter()
        .any(|v| v == "registry-actions")
    {
        return Err(Failure::new(
            "MANAGEMENT_FEATURE_UNAVAILABLE",
            6,
            "当前环境的管理服务不支持单接口生命周期操作；未发送预览或写入。",
        )
        .with_hint(
            "核对管理账号和环境。具备 registry-actions 能力后再试；不要切到生产环境代试。",
        ));
    }
    let plan: Plan = http::request(
        client
            .post(format!("{base}/drafts/{id}/actions/preview"))
            .bearer_auth(&token.access_token)
            .json(&Request {
                system_environment_id: &system,
                action,
                channel,
            }),
    )
    .await?;
    plans::validate_plan(stored, &plan)?;
    match &plan.snapshot {
        PlanSnapshot::Registry(s)
            if s.system_environment_id == system
                && s.draft_id == id
                && s.action == action
                && s.channel == channel =>
        {
            let hint = if plan.state == "READY" {
                "仅预览，未改变接口。核对系统、动作、版本与开关，明确同意后用原管理账号运行 dt-cli manage apply --id <planId> --digest <digest>。"
            } else {
                "未执行。查看 snapshot.issues 及计划状态；处理后再重新预览。"
            };
            Ok(Preview { plan, hint })
        }
        _ => Err(crate::http::protocol()),
    }
}
