//! 原计划与请求号的本地恢复；未知结果只回读，不盲目换号重发。
use super::super::{handle, model::PlatformProfile, session, transport};
use super::{http, model::*};
use crate::output::PartialData;
use crate::{
    Runtime,
    output::{Failure, Result, invalid},
    private_store,
};
use std::path::PathBuf;

fn publication_schemas_allowed(contract: &Definition) -> bool {
    let event = contract.sse.as_ref().map(|sse| sse.event_schema.as_str());
    contract
        .parameters
        .iter()
        .filter_map(|p| p.schema.as_deref())
        .chain(contract.request_schema.as_deref())
        .chain(contract.response_schema.as_deref())
        .chain(event)
        .all(publication_schema_allowed)
}

// 仅遍历 JSON Schema 的子模式。属性名、示例对象和默认值里的 enum 是业务数据。
fn publication_schema_allowed(raw: &str) -> bool {
    use serde_json::Value;

    fn allowed(schema: &Value) -> bool {
        match schema {
            Value::Bool(_) => true,
            Value::Object(fields) => fields.iter().all(|(name, value)| match name.as_str() {
                "enum" => false,
                "properties" | "patternProperties" | "$defs" | "definitions"
                | "dependentSchemas" => value
                    .as_object()
                    .is_some_and(|map| map.values().all(allowed)),
                "allOf" | "oneOf" | "anyOf" | "prefixItems" => value
                    .as_array()
                    .is_some_and(|list| list.iter().all(allowed)),
                "items" if value.is_array() => value
                    .as_array()
                    .is_some_and(|list| list.iter().all(allowed)),
                "items"
                | "contains"
                | "additionalItems"
                | "additionalProperties"
                | "propertyNames"
                | "unevaluatedItems"
                | "unevaluatedProperties"
                | "if"
                | "then"
                | "else"
                | "not"
                | "contentSchema" => allowed(value),
                "dependencies" => value
                    .as_object()
                    .is_some_and(|map| map.values().all(|dep| dep.is_array() || allowed(dep))),
                _ => true,
            }),
            _ => false,
        }
    }

    serde_json::from_str(raw).is_ok_and(|schema| allowed(&schema))
}

fn location(rt: &Runtime, id: &str) -> Result<PathBuf> {
    if !handle(id) {
        return Err(invalid());
    }
    Ok(rt
        .root
        .join("platform-management-executions")
        .join(format!("{id}.json")))
}
fn validate(stored: &PlatformProfile, id: &str, record: &LocalExecution) -> Result<()> {
    if record.schema_version != 1
        || record.plan_id != id
        || record.origin != stored.origin
        || record.subject_id != stored.subject_id
        || record.environment != stored.environment
        || !handle(&record.request_id)
    {
        return Err(Failure::new(
            "MANAGEMENT_CONTEXT_MISMATCH",
            4,
            "原计划记录属于其他身份或环境。",
        ));
    }
    Ok(())
}
pub(super) async fn plan(rt: &Runtime, stored: &PlatformProfile, file: &str) -> Result<Plan> {
    let bytes = std::fs::read(file).map_err(|_| invalid())?;
    if bytes.len() > 3145728 {
        return Err(invalid());
    }
    let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|_| {
        Failure::new(
            "MANAGEMENT_INPUT_INVALID",
            2,
            "清单有未知字段或类型错误，请按管理协议填写。",
        )
    })?;
    if manifest.protocol_version != 1
        || manifest.environment != stored.environment
        || manifest.system.environment != stored.environment
        || manifest.selections.is_empty()
        || manifest.selections.len() > 100
    {
        return Err(invalid());
    }
    let credential = session::access(rt, stored).await?;
    // 发送原始传输字节，使服务端严格解码继续拒绝嵌套未知字段，不在重序列化中丢弃。
    let planned: Plan = http::request(
        transport::client()?
            .post(format!("{}/platform/management/plans", stored.origin))
            .bearer_auth(&credential.access_token)
            .header("Content-Type", "application/json")
            .body(bytes),
    )
    .await?;
    validate_plan(stored, &planned)?;
    let PlanSnapshot::Manifest(snapshot) = &planned.snapshot else {
        return Err(crate::http::protocol());
    };
    if snapshot.system.system_id != manifest.system.system_id
        || (snapshot.carry_internal && !manifest.carry_internal)
        || !grants_within_request(&manifest.grants, &snapshot.grants)
    {
        return Err(crate::http::protocol());
    }
    Ok(planned)
}
// 版本 0 由计划固定；不得借此变更授权主体或将撤销变成授权。
fn grants_within_request(requested: &[Grant], planned: &[Grant]) -> bool {
    planned.iter().all(|actual| {
        requested.iter().any(|request| {
            actual.principal_type == request.principal_type
                && actual.enabled == request.enabled
                && (request.version == 0 || request.version == actual.version)
                && match request.principal_type {
                    Principal::User | Principal::UserDeny => request
                        .principal_id
                        .split(',')
                        .any(|id| !id.trim().is_empty() && id.trim() == actual.principal_id),
                    Principal::AllEmployees => actual.principal_id == "*",
                    Principal::PlatformRole => request.principal_id == actual.principal_id,
                }
        })
    })
}

pub(super) fn validate_plan(stored: &PlatformProfile, plan: &Plan) -> Result<()> {
    if plan.protocol_version != 1
        || !handle(&plan.plan_id)
        || !super::workspace::digest(&plan.digest)
        || plan.environment != stored.environment
        || plan.actor_id != format!("EMPLOYEE:{}", stored.subject_id)
        || match &plan.snapshot {
            PlanSnapshot::Manifest(snapshot) => snapshot.system.environment != stored.environment,
            PlanSnapshot::Registry(snapshot) => !snapshot.valid(&stored.environment, &plan.state),
        }
    {
        return Err(crate::http::protocol());
    }
    Ok(())
}
pub(super) async fn inspect(rt: &Runtime, stored: &PlatformProfile, id: &str) -> Result<Plan> {
    location(rt, id)?;
    let credential = session::access(rt, stored).await?;
    let plan: Plan = http::request(
        transport::client()?
            .get(format!("{}/platform/management/plans/{id}", stored.origin))
            .bearer_auth(&credential.access_token),
    )
    .await?;
    validate_plan(stored, &plan)?;
    if plan.plan_id != id {
        return Err(crate::http::protocol());
    }
    Ok(plan)
}
fn validate_result(
    stored: &PlatformProfile,
    id: &str,
    digest: Option<&str>,
    result: &Application,
) -> Result<()> {
    if result.protocol_version != 1
        || result.plan_id != id
        || digest.is_some_and(|d| d != result.digest)
        || result
            .published
            .iter()
            .any(|p| p.contract.environment != stored.environment)
    {
        return Err(crate::http::protocol());
    }
    Ok(())
}
async fn remote_status(
    stored: &PlatformProfile,
    id: &str,
    credential: &str,
) -> Result<Application> {
    http::request(
        transport::client()?
            .get(format!(
                "{}/platform/management/plans/{id}/status",
                stored.origin
            ))
            .bearer_auth(credential),
    )
    .await
}
pub(super) async fn status(
    rt: &Runtime,
    stored: &PlatformProfile,
    id: &str,
) -> Result<Application> {
    let path = location(rt, id)?;
    let _lock = crate::profile::lock(&rt.root, &format!("management-plan-{id}")).await?;
    let mut local: Option<LocalExecution> = private_store::read(&path)?;
    if let Some(record) = &local {
        validate(stored, id, record)?;
    }
    let credential = session::access(rt, stored).await?;
    let result = remote_status(stored, id, &credential.access_token).await?;
    validate_result(
        stored,
        id,
        local.as_ref().map(|r| r.digest.as_str()),
        &result,
    )?;
    if let Some(record) = &mut local {
        reconcile_request(record, &result)?;
        record.state = result.state.clone();
        private_store::write(&path, record)?;
    }
    Ok(result)
}
fn application_blocker(plan: &Plan, digest: &str) -> Option<Failure> {
    if plan.digest != digest {
        return Some(
            Failure::new("PLAN_DIGEST_MISMATCH", 2, "计划摘要不符，未应用。")
                .with_hint("用 dt-cli manage inspect --id <原计划编号> 重新核对内容和摘要。"),
        );
    }
    if plan.state == "EXPIRED" {
        return Some(Failure::new("PLAN_EXPIRED", 2, "计划已过期，未应用。")
            .with_hint("先用 dt-cli manage status --id <原计划编号> 核对执行结果，确认未生效后再生成新计划。"));
    }
    if let PlanSnapshot::Registry(s) = &plan.snapshot {
        if plan.state != "READY" || !s.issues.is_empty() || !s.valid(&plan.environment, &plan.state)
        {
            return Some(Failure::new("PLAN_NOT_READY", 2, "当前接口动作未就绪，未执行。").with_hint("用 dt-cli manage inspect --id <原计划号> 核对当前状态与 issues，再准备新预览。"));
        }
        return None;
    }
    let PlanSnapshot::Manifest(snapshot) = &plan.snapshot else {
        unreachable!()
    };
    if plan.state != "READY"
        || snapshot.operations.is_empty()
        || snapshot.operations.iter().any(|op| {
            !op.issues.is_empty()
                || op.contract.environment != plan.environment
                || op.contract.system_id != snapshot.system.system_id
        })
    {
        return Some(
            Failure::new("PLAN_NOT_READY", 2, "计划尚未就绪，未应用。").with_hint(
                "用 dt-cli manage inspect --id <原计划编号> 核对 issues，补齐后重新生成计划。",
            ),
        );
    }
    // 只检查新登记的生效契约。来源快照和已发布版本保留原样。
    for operation in &snapshot.operations {
        if operation.change == "NEW" && !publication_schemas_allowed(&operation.contract) {
            return Some(Failure::new(
                "MANAGEMENT_SCHEMA_INVALID",
                2,
                "新登记的生效 Schema 格式错误或含 enum 约束，请核对人工修订后重新生成计划。",
            ));
        }
    }
    None
}

pub(super) async fn apply(
    rt: &Runtime,
    stored: &PlatformProfile,
    id: &str,
    digest: &str,
    request_id: Option<&str>,
    retry: bool,
) -> Result<Application> {
    let path = location(rt, id)?;
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid());
    }
    let _lock = crate::profile::lock(&rt.root, &format!("management-plan-{id}")).await?;
    let existing: Option<LocalExecution> = private_store::read(&path)?;
    let credential = session::access(rt, stored).await?;
    let mut record = if let Some(record) = existing {
        validate(stored, id, &record)?;
        if record.digest != digest || request_id.is_some_and(|r| r != record.request_id) {
            return Err(Failure::new(
                "EXECUTION_REQUEST_CONFLICT",
                2,
                "已保存原执行内容，请回读原计划。",
            ));
        }
        let authority = remote_status(stored, id, &credential.access_token).await?;
        validate_result(stored, id, Some(digest), &authority)?;
        let mut record = record;
        reconcile_request(&mut record, &authority)?;
        if authority.state == "APPLIED" {
            record.state.clone_from(&authority.state);
            private_store::write(&path, &record)?;
            return Ok(authority);
        }
        if !retry
            || !["RETRYABLE", "PROCESSING", "READY"].contains(&authority.state.as_str())
            || (authority.state == "PROCESSING"
                && authority.next_action != "RETRY_ORIGINAL_REQUEST")
        {
            return Ok(authority);
        }
        record
    } else {
        let plan = inspect(rt, stored, id).await?;
        if let Some(failure) = application_blocker(&plan, digest) {
            return Err(failure);
        }
        let request_id = request_id
            .map(str::to_owned)
            .unwrap_or_else(crate::login::random);
        if !handle(&request_id) {
            return Err(invalid());
        }
        LocalExecution {
            schema_version: 1,
            origin: stored.origin.clone(),
            subject_id: stored.subject_id.clone(),
            environment: stored.environment.clone(),
            plan_id: id.into(),
            digest: digest.into(),
            request_id,
            state: "UNKNOWN".into(),
        }
    };
    record.state = "UNKNOWN".into();
    private_store::write(&path, &record)?;
    let response: Result<Application> = http::request(
        transport::client()?
            .post(format!(
                "{}/platform/management/plans/{id}/apply",
                stored.origin
            ))
            .bearer_auth(&credential.access_token)
            .json(&Apply {
                digest,
                request_id: &record.request_id,
            }),
    )
    .await;
    let result = match response {
        Ok(result) => result,
        Err(error) if ["NETWORK_ERROR", "PROTOCOL_ERROR"].contains(&error.code) => {
            if let Ok(authority) = remote_status(stored, id, &credential.access_token).await
                && authority.state == "APPLIED"
            {
                authority
            } else {
                let mut unknown = Failure::new(
                    "APPLICATION_RESULT_UNKNOWN",
                    5,
                    "应用结果尚未确认，请用原计划编号查询状态。",
                );
                unknown.details = Some(Box::new(crate::output::Details {
                    plan_id: Some(record.plan_id.clone()),
                    request_id: Some(record.request_id.clone()),
                    ..Default::default()
                }));
                return Err(unknown);
            }
        }
        Err(mut error) => {
            error.recovery = Some(recovery(&record));
            return Err(error);
        }
    };
    validate_result(stored, id, Some(digest), &result)?;
    reconcile_request(&mut record, &result)?;
    record.state = result.state.clone();
    if let Err(mut error) = private_store::write(&path, &record) {
        error.partial_data = Some(Box::new(PartialData::Application(result)));
        error.recovery = Some(recovery(&record));
        return Err(error);
    }
    Ok(result)
}

// 同一计划已由另一个请求完成时，回读并保存权威原请求号，不生成另一份主数据。
fn reconcile_request(record: &mut LocalExecution, result: &Application) -> Result<()> {
    if let Some(request) = &result.request_id {
        if !handle(request) {
            return Err(crate::http::protocol());
        }
        if request != &record.request_id {
            if result.state != "APPLIED" {
                return Err(crate::http::protocol());
            }
            record.request_id = request.clone();
        }
    }
    Ok(())
}

fn recovery(record: &LocalExecution) -> crate::output::Recovery {
    crate::output::Recovery {
        environment: Some(record.environment.clone()),
        purpose: "management".into(),
        plan_id: Some(record.plan_id.clone()),
        request_id: Some(record.request_id.clone()),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn grants_follow_platform_expansion_without_adding_people_or_roles() {
        for principal_type in [Principal::User, Principal::UserDeny] {
            let request = Grant {
                version: 0,
                principal_type,
                principal_id: "001, 002,001".into(),
                enabled: true,
            };
            let grant = |id: &str| Grant {
                principal_id: id.into(),
                ..request.clone()
            };
            let requested = std::slice::from_ref(&request);
            assert!(grants_within_request(
                requested,
                &[grant("001"), grant("002")]
            ));
            assert!(!grants_within_request(requested, &[grant("003")]));
            assert!(!grants_within_request(requested, &[grant("1")]));
        }
        let mut request = Grant {
            version: 0,
            principal_type: Principal::AllEmployees,
            principal_id: String::new(),
            enabled: true,
        };
        let all = Grant {
            principal_id: "*".into(),
            ..request.clone()
        };
        assert!(grants_within_request(
            std::slice::from_ref(&request),
            &[all]
        ));
        request.principal_type = Principal::PlatformRole;
        request.principal_id = "INTERNAL_DEVELOPER".into();
        let admin = Grant {
            principal_id: "OPS_ADMIN".into(),
            ..request.clone()
        };
        assert!(!grants_within_request(&[request], &[admin]));
    }

    #[test]
    fn a_resolved_grant_cannot_switch_principal_version_or_action() {
        let mut grant = Grant {
            version: 0,
            principal_type: Principal::User,
            principal_id: "001".into(),
            enabled: true,
        };
        let requested = vec![grant.clone()];
        grant.version = 3;
        let resolved = vec![grant.clone()];
        assert!(grants_within_request(&requested, &resolved));
        for other in [
            Grant {
                principal_type: Principal::AllEmployees,
                ..grant.clone()
            },
            Grant {
                enabled: false,
                ..grant.clone()
            },
            Grant {
                principal_id: "002".into(),
                ..grant.clone()
            },
            Grant {
                version: 4,
                ..grant.clone()
            },
        ] {
            assert!(!grants_within_request(&resolved, &[other]));
        }
    }

    #[test]
    fn recovery_keeps_original_plan_actor_digest_and_request() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/platform-records/running.json"
        ))
        .unwrap();
        let mut stored: PlatformProfile =
            serde_json::from_value(fixture["record"]["profile"].clone()).unwrap();
        stored.purpose = super::super::super::model::SessionPurpose::Management;
        let id = "P".repeat(43);
        let mut record = LocalExecution {
            schema_version: 1,
            origin: stored.origin.clone(),
            environment: stored.environment.clone(),
            subject_id: stored.subject_id.clone(),
            plan_id: id.clone(),
            digest: "a".repeat(64),
            request_id: "R".repeat(43),
            state: "UNKNOWN".into(),
        };
        validate(&stored, &id, &record).unwrap();
        assert!(validate(&stored, &"Q".repeat(43), &record).is_err());
        let mut other = stored.clone();
        other.subject_id.push('0');
        assert!(validate(&other, &id, &record).is_err());
        let mut result: Application = serde_json::from_value(json!({
            "protocolVersion":1, "planId":id, "digest":record.digest, "state":"RETRYABLE",
            "requestId":"T".repeat(43), "published":[], "projection":"PENDING",
            "businessVerification":"PENDING", "nextAction":"RETRY_ORIGINAL_REQUEST"
        }))
        .unwrap();
        validate_result(&stored, &id, Some(&record.digest), &result).unwrap();
        assert!(validate_result(&stored, &id, Some(&"b".repeat(64)), &result).is_err());
        assert!(reconcile_request(&mut record, &result).is_err());
        assert_eq!(record.request_id, "R".repeat(43));
        result.state = "APPLIED".into();
        reconcile_request(&mut record, &result).unwrap();
        assert_eq!(record.request_id, "T".repeat(43));
    }

    #[test]
    fn only_a_ready_reviewed_plan_checks_the_effective_new_schema() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/platform-records/running.json"
        ))
        .unwrap();
        let contract = &fixture["record"]["published"]["contract"];
        let source_schema = r#"{"type":"string","enum":["A"]}"#;
        let mut source = contract.clone();
        source["requestSchema"] = json!(source_schema);
        let mut plan: Plan = serde_json::from_value(json!({
            "protocolVersion":1,"planId":"P".repeat(43),"digest":"a".repeat(64),
            "actorId":"EMPLOYEE:1","environment":contract["environment"],"expiresAt":9999999999u64,"state":"READY",
            "snapshot":{
                "system":{"systemId":contract["systemId"],"title":"fixture","environment":contract["environment"],
                    "allowedOrigins":[],"route":{"upstreamBaseUrl":"https://fixture.invalid","authenticationMode":"NONE","timeoutMillis":1000},"enabled":true},
                "expectedGrantsDigest":"a","expectedAliasesDigest":"b","sourceDigest":"c",
                "grants":[],"carryInternal":false,"operations":[{
                    "sourceKey":"GET /fixture","apiId":0,"expectedRevision":0,"expectedAccessRevision":0,
                    "previousVersion":0,"expectedVersion":1,"change":"NEW","contract":contract,
                    "source":{"sourceKey":"GET /fixture","contract":source,"extracted":source,"issues":[]},
                    "overrides":{"adjusted":contract,"fields":["requestSchema"]},
                    "classificationConfirmed":true,"issues":[]
                }]
            }
        })).unwrap();
        let digest = plan.digest.clone();
        assert!(application_blocker(&plan, &digest).is_none());
        assert_eq!(
            application_blocker(&plan, &"b".repeat(64)).unwrap().code,
            "PLAN_DIGEST_MISMATCH"
        );
        plan.state = "EXPIRED".into();
        assert_eq!(
            application_blocker(&plan, &digest).unwrap().code,
            "PLAN_EXPIRED"
        );
        plan.state = "READY".into();
        let PlanSnapshot::Manifest(s) = &mut plan.snapshot else {
            panic!()
        };
        s.operations[0].contract.request_schema = Some(source_schema.into());
        assert_eq!(
            application_blocker(&plan, &digest).unwrap().code,
            "MANAGEMENT_SCHEMA_INVALID"
        );
        let PlanSnapshot::Manifest(s) = &mut plan.snapshot else {
            panic!()
        };
        s.operations[0].change = "UNCHANGED".into();
        assert!(application_blocker(&plan, &digest).is_none());
        let PlanSnapshot::Manifest(s) = &plan.snapshot else {
            panic!()
        };
        assert_eq!(
            s.operations[0].source.extracted.request_schema.as_deref(),
            Some(source_schema)
        );
    }

    #[test]
    fn new_contract_rejects_nested_enums_in_all_published_schema_slots() {
        let record: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/platform-records/running.json"
        ))
        .unwrap();
        let mut input = record["record"]["published"]["contract"].clone();
        let nested = r#"{"type":"object","properties":{"rows":{"type":"array","items":{"oneOf":[{"enum":["A"]}]}}}}"#;
        let clean = r#"{"type":"object","required":["enum"],"properties":{"enum":{"type":"string"}},"examples":[{"enum":"A"}]}"#;
        input["requestSchema"] = json!(clean);
        input["responseSchema"] = json!(clean);
        input["sse"] = json!({"maxEventBytes":1024,"maxConnectionSeconds":60,
                              "terminalEvents":["done"],"eventSchema":clean});
        for location in ["QUERY", "HEADER", "PATH", "FORM"] {
            input["parameters"] = json!([{"name":"item","location":location,"required":true,
                                          "schema":clean,"style":null,"explode":false}]);
            let contract: Definition = serde_json::from_value(input.clone()).unwrap();
            let original = serde_json::to_value(&contract).unwrap();
            assert!(publication_schemas_allowed(&contract));
            assert_eq!(serde_json::to_value(&contract).unwrap(), original);
            for pointer in [
                "/requestSchema",
                "/responseSchema",
                "/parameters/0/schema",
                "/sse/eventSchema",
            ] {
                let mut invalid = input.clone();
                *invalid.pointer_mut(pointer).unwrap() = json!(nested);
                let contract: Definition = serde_json::from_value(invalid).unwrap();
                assert!(!publication_schemas_allowed(&contract));
            }
        }
        assert!(!publication_schema_allowed("{"));
    }
}
