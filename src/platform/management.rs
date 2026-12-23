//! 本人平台管理命名空间；独立用途记录，不复用门户 Cookie 或员工业务凭证。
mod http;
mod lifecycle;
pub(crate) mod model;
mod plans;
mod query_model;
mod workspace;

use super::{
    endpoints, login_flow, model::SessionPurpose, read_profile_for, serialize, session, transport,
};
use crate::{
    Runtime,
    output::{Result, invalid},
    profile,
};

pub(super) async fn execute(
    rt: &Runtime,
    options: &crate::interface::request::Management,
) -> Result<serde_json::Value> {
    let action = options.action;
    let name =
        super::context::selected(rt, options.profile.as_deref(), SessionPurpose::Management)?;
    profile::validate_name(&name)?;
    if action == "login" {
        let login = options.login.as_ref().ok_or_else(invalid)?;
        let endpoint = endpoints::resolve(&login.environment, login.origin.as_deref())?;
        return serialize(
            login_flow::login_platform(
                rt,
                &name,
                &endpoint,
                "platform-management",
                login.no_browser,
                SessionPurpose::Management,
            )
            .await?,
        );
    }
    if action == "logout"
        && !crate::private_store::validate(
            &super::profile_path_for(rt, &name, SessionPurpose::Management),
            false,
        )?
    {
        return serialize(session::absent_logout());
    }
    let stored = read_profile_for(rt, &name, SessionPurpose::Management)?;
    match action {
        "check" => serialize(session::me(rt, &stored).await?),
        "logout" => serialize(session::logout(rt, &name, &stored).await?),
        "workspace" | "settings-show" | "settings-update" | "draft-export" | "draft-put" => {
            workspace::execute(rt, &stored, &name, options).await
        }
        "draft-publish" | "draft-enable" | "draft-disable" | "draft-offline" | "draft-resume"
        | "draft-delete" => serialize(lifecycle::preview(rt, &stored, options).await?),
        "plan" => serialize(plans::plan(rt, &stored, &options.manifest).await?),
        "inspect" => serialize(
            plans::inspect(rt, &stored, options.id.as_deref().ok_or_else(invalid)?).await?,
        ),
        "status" => {
            serialize(plans::status(rt, &stored, options.id.as_deref().ok_or_else(invalid)?).await?)
        }
        "apply" => serialize(
            plans::apply(
                rt,
                &stored,
                options.id.as_deref().ok_or_else(invalid)?,
                &options.digest,
                options.request_id.as_deref(),
                options.retry,
            )
            .await?,
        ),
        "capabilities" | "systems" | "drafts" | "versions" | "grants" | "audit" => {
            let mut url =
                url::Url::parse(&format!("{}/platform/management/{action}", stored.origin))
                    .map_err(|_| invalid())?;
            let id = options.id.as_deref();
            if let Some(id) = id {
                let path = match action {
                    "systems" => {
                        let system = workspace::system_id(id, &stored.environment)?;
                        format!("/platform/management/systems/{system}")
                    }
                    "drafts" | "versions" | "grants" => {
                        workspace::draft_id(id, &stored.environment)?;
                        if action == "drafts" {
                            format!("/platform/management/drafts/{id}")
                        } else {
                            format!("/platform/management/drafts/{id}/{action}")
                        }
                    }
                    "audit" if super::handle(id) => {
                        format!("/platform/management/plans/{id}/audit")
                    }
                    _ => return Err(invalid()),
                };
                url.set_path(&path);
            }
            if let Some(page) = options.page {
                url.query_pairs_mut()
                    .append_pair("page", &page.to_string())
                    .append_pair("pageSize", "20");
            }
            if let Some(system) = options.system.as_deref() {
                url.query_pairs_mut().append_pair(
                    "systemEnvironmentId",
                    &workspace::system_id(system, &stored.environment)?,
                );
            }
            let credential = session::access(rt, &stored).await?;
            let request = transport::client()?
                .get(url)
                .bearer_auth(&credential.access_token);
            match action {
                "capabilities" => serialize(http::request::<model::Capabilities>(request).await?),
                "systems" if id.is_some() => {
                    serialize(http::request::<model::SystemView>(request).await?)
                }
                "systems" => {
                    serialize(http::request::<model::Page<model::SystemView>>(request).await?)
                }
                "drafts" if id.is_some() => {
                    let draft = http::request::<query_model::Draft>(request).await?;
                    workspace::check_draft(
                        &draft,
                        &stored.environment,
                        options.system.as_deref(),
                        id,
                    )?;
                    serialize(draft)
                }
                "drafts" => {
                    let drafts = http::request::<query_model::DraftPage>(request).await?;
                    for draft in &drafts.items {
                        workspace::check_draft(
                            draft,
                            &stored.environment,
                            options.system.as_deref(),
                            None,
                        )?;
                    }
                    serialize(drafts)
                }
                "versions" => serialize(
                    http::request::<model::Page<super::contract::Published>>(request).await?,
                ),
                "grants" => serialize(http::request::<model::Page<model::Grant>>(request).await?),
                "audit" => {
                    serialize(http::request::<model::Page<query_model::AuditEvent>>(request).await?)
                }
                _ => Err(invalid()),
            }
        }
        _ => Err(invalid()),
    }
}
