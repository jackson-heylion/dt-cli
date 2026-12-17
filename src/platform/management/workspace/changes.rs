//! 显式预览→本人确认→至多一次 PUT。确认绑定同一会话、环境、目标和原请求字节，
//! 不替代服务端实时核权与乐观并发校验。响应不确定时只提供只读核对命令。
use super::{
    Access, Checked, Draft, Failure, Management, Result, Serialize, Summary, System, SystemView,
    Value, check_draft, drafts, http, invalid, scope_error, serialize,
};
use crate::output::{Details, RecoveryAction};
use sha2::{Digest, Sha256};
use std::time::Duration;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsRequest<'a> {
    expected_digest: &'a str,
    timeout_millis: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Preview<'a, T> {
    state: &'static str,
    action: &'static str,
    system: &'a System,
    change: T,
    #[serde(skip_serializing_if = "Option::is_none")]
    confirmation_digest: Option<String>,
    hint: &'static str,
}

struct Change<'a> {
    access: &'a Access<'a>,
    system: &'a System,
    options: &'a Management,
    endpoint: String,
    body: Vec<u8>,
}

impl Change<'_> {
    /// 原样重读服务器配置；配置、身份或文件改变时不沿用旧确认。
    fn review<T: Serialize>(
        &self,
        action: &'static str,
        change: T,
        unchanged: bool,
        hint: &'static str,
    ) -> Checked<Option<Value>> {
        let p = self.access.profile;
        let binding = serde_json::to_vec(&(
            "dt-cli/management/put/v1",
            &p.origin,
            &p.environment,
            &p.purpose,
            &p.domain,
            &p.subject_id,
            &p.session_id,
            self.access.name,
            &self.endpoint,
            &self.system.id,
            self.system.api_service_id,
            self.system.authority,
            &self.system.configuration_digest,
            &self.options.id,
            action,
        ))
        .map_err(|_| crate::http::protocol())?;
        let hash = Sha256::new()
            .chain_update(binding)
            .chain_update([0])
            .chain_update(&self.body);
        let digest = format!("{:x}", hash.finalize());
        if let Some(confirmed) = &self.options.confirmation {
            if confirmed != &digest {
                let mut error = Failure::new(
                    "MANAGEMENT_CONFIRMATION_CHANGED",
                    2,
                    "确认摘要与当前身份、目标、配置或本次内容不符，未保存。",
                );
                error.hint = "移除 --confirm 重新预览并人工核对，不要自动替换确认摘要。";
                return Err(error.into());
            }
            if !unchanged {
                return Ok(None);
            }
        }
        serialize(Preview {
            state: if unchanged { "UNCHANGED" } else { "PREVIEW" },
            action,
            system: self.system,
            change,
            confirmation_digest: (!unchanged).then_some(digest),
            hint: if unchanged {
                "与当前内容一致，没有发送保存请求，无需 --confirm。"
            } else {
                hint
            },
        })
        .map(Some)
        .map_err(Into::into)
    }

    fn unknown(&self, operation_id: Option<&str>) -> Failure {
        let mut failure = Failure::new(
            "MANAGEMENT_RESULT_UNKNOWN",
            5,
            "未收到可核验的保存结果。操作可能已生效，请回读原对象，切勿直接重发。",
        );
        let mut recovery = crate::platform::recovery::bound(self.access.name, self.access.profile);
        let mut argv = vec!["dt-cli".into(), "manage".into()];
        if let Some(id) = &self.options.id {
            argv.extend(["drafts".into(), "--id".into(), id.clone()]);
        } else if let Some(op) = operation_id {
            argv.extend(["workspace".into(), format!("--query={op}")]);
        } else {
            argv.extend(["settings".into(), "show".into()]);
        }
        argv.extend([
            format!("--system={}", self.system.id),
            format!("--profile={}", self.access.name),
        ]);
        recovery.actions.push(RecoveryAction {
            id: "read-management-target",
            argv,
            requires_interaction: false,
            reason: "只读核对原系统或草稿，不重试保存。",
        });
        failure.details = Some(Box::new(Details {
            next_action: Some("READ_MANAGEMENT_TARGET".into()),
            ..Default::default()
        }));
        failure.hint =
            "按 meta.recovery.actions 中的只读命令核对原对象和目标值。未查到记录也不要重新提交。";
        failure.recovery = Some(recovery);
        failure
    }

    async fn send<T: serde::de::DeserializeOwned>(&mut self, operation: Option<&str>) -> Result<T> {
        let client = crate::http::client_builder()
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(
                crate::constants::query::REQUEST_SECONDS,
            ))
            .build()
            .map_err(|_| crate::http::protocol())?;
        let request = client
            .put(self.access.url(&self.endpoint))
            .bearer_auth(self.access.token)
            .header("Content-Type", "application/json")
            .body(std::mem::take(&mut self.body));
        http::request(request).await.map_err(|failure| {
            if failure
                .details
                .as_ref()
                .and_then(|d| d.http_status)
                .is_some_and(|status| (400..500).contains(&status))
            {
                failure
            } else {
                self.unknown(operation)
            }
        })
    }
}

pub(super) async fn settings(
    access: &Access<'_>,
    system: &System,
    options: &Management,
) -> Result<Value> {
    let timeout_millis = options.timeout_millis.ok_or_else(invalid)?;
    if !system.settings_editable {
        return Err(http::release_required());
    }
    let input = SettingsRequest {
        expected_digest: &system.configuration_digest,
        timeout_millis,
    };
    let mut change = Change {
        access,
        system,
        options,
        endpoint: format!("systems/{}/settings", system.id),
        body: serde_json::to_vec(&input).map_err(|_| invalid())?,
    };
    if let Some(preview) = change.review(
        "UPDATE_TIMEOUT", input, timeout_millis == system.timeout_millis,
        "尚未保存。仅无发布记录的系统可快捷修改超时。核对原值和新值后，原命令加 --confirm <confirmationDigest>；提交时重新核权。",
    )? {
        return Ok(preview);
    }
    let response: SystemView = change.send(None).await?;
    let saved = System::checked(response, &access.profile.environment, Some(&system.id))
        .map_err(|_| change.unknown(None))?;
    if saved.timeout_millis != timeout_millis
        || saved.api_service_id != system.api_service_id
        || saved.configuration_digest == system.configuration_digest
    {
        return Err(change.unknown(None));
    }
    #[derive(Serialize)]
    struct Saved {
        state: &'static str,
        system: System,
    }
    serialize(Saved {
        state: "SAVED",
        system: saved,
    })
}

pub(super) async fn put_draft(
    access: &Access<'_>,
    system: &System,
    options: &Management,
) -> Result<Value> {
    let (input, body) = drafts::read(
        options.input_file.as_deref().ok_or_else(invalid)?,
        system,
        options.id.is_none(),
    )?;
    let current = if let Some(id) = &options.id {
        let original = access.draft(system, id).await?;
        if original.contract.operation_id != input.contract.operation_id {
            return Err(
                scope_error("文件中的 contract.operationId 与原草稿不一致，未保存。").with_hint(
                    "核对 --id 和导出文件，编辑时保留原接口标识，不要改用 --new 绕过检查。",
                ),
            );
        }
        if original.revision != input.expected_revision {
            return Err(http::draft_changed());
        }
        Some(original)
    } else {
        None
    };
    let mut change = Change {
        access,
        system,
        options,
        endpoint: "drafts".into(),
        body,
    };
    let c = &input.contract;
    let fields = drafts::changed_fields(current.as_ref(), &input)?;
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Proposed<'a> {
        draft_id: Option<&'a str>,
        operation_id: &'a str,
        expected_revision: u64,
        previous: Option<Summary<'a>>,
        title: &'a str,
        method: &'static str,
        path: &'a str,
        effect: &'a Option<crate::platform::contract::Effect>,
        classification_confirmed: bool,
        changed_fields: &'a [String],
    }
    let proposed = Proposed {
        draft_id: options.id.as_deref(),
        operation_id: &c.operation_id,
        expected_revision: input.expected_revision,
        previous: current.as_ref().map(Summary::from),
        title: &c.title,
        method: c.method.text(),
        path: &c.path,
        effect: &c.effect,
        classification_confirmed: input.classification_confirmed,
        changed_fields: &fields,
    };
    if let Some(preview) = change.review(
        if current.is_some() { "EDIT_DRAFT" } else { "CREATE_DRAFT" },
        proposed, fields.is_empty(),
        "尚未保存。核对文件、所列差异和读写分类后，原命令加 --confirm <confirmationDigest>；服务端重新核权，只保存草稿，不发布、不授权。",
    )? {
        return Ok(preview);
    }
    let op = Some(c.operation_id.as_str());
    let saved: Draft = change.send(op).await?;
    if check_draft(
        &saved,
        &access.profile.environment,
        Some(&system.id),
        options.id.as_deref(),
    )
    .is_err()
        || saved.revision != input.expected_revision + 1
        || saved.classification_confirmed != input.classification_confirmed
        || serialize(&saved.contract)? != serialize(c)?
    {
        return Err(change.unknown(op));
    }
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Saved<'a> {
        state: &'static str,
        system_environment_id: &'a str,
        draft: Summary<'a>,
        hint: &'static str,
    }
    serialize(Saved {
        state: "SAVED",
        system_environment_id: &system.id,
        draft: Summary::from(&saved),
        hint: "仅保存了草稿，不代表已发布或授权。用 dt-cli manage drafts --system <系统> --id <编号:环境> 查看检查结果。",
    })
}
