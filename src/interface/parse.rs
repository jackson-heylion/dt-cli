use super::{flag, request::*, string};
use crate::output::{Failure, Result, invalid};
use clap::ArgMatches;
fn owned(m: &ArgMatches, key: &str) -> Option<String> {
    string(m, key).map(str::to_owned)
}
fn text(m: &ArgMatches, key: &str) -> String {
    owned(m, key).unwrap_or_default()
}
fn number(m: &ArgMatches, key: &str, default: u32) -> Result<u32> {
    string(m, key)
        .map(|v| v.parse().map_err(|_| invalid()))
        .unwrap_or(Ok(default))
}
fn page(m: &ArgMatches) -> Result<u32> {
    number(m, "page", 1)
        .ok()
        .filter(|v| (1..=100000).contains(v))
        .ok_or_else(|| {
            Failure::new("INVALID_ARGUMENT", 2, "--page 应为 1 到 100000 的整数。")
                .with_hint("从 --page 1 开始查看，或省略 --page 使用第一页。")
        })
}
fn target(m: &ArgMatches) -> Result<Target> {
    let version = string(m, "version")
        .map(|v| {
            v.parse::<u64>().ok().filter(|v| *v > 0).ok_or_else(|| {
                Failure::new("INVALID_ARGUMENT", 2, "--version 需要正整数接口版本号。")
                    .with_hint("请核对所选接口的发布版本。查看客户端版本请用 dt-cli version。")
            })
        })
        .transpose()?;
    Ok(Target {
        operation: text(m, "operation"),
        alias: text(m, "alias"),
        system: text(m, "system"),
        version,
    })
}
fn reference(m: &ArgMatches) -> Result<Reference> {
    let error = || {
        Failure::new(
            "INVALID_ARGUMENT",
            2,
            "请用 --operation 接口标识@正整数版本 选择 1 至 100 个接口；多个接口重复此参数。",
        )
        .with_hint("用 dt-cli search 确认原环境下的 operationId 与 operationVersion。")
    };
    let values = m.get_many::<String>("operation").ok_or_else(error)?;
    if !(1..=100).contains(&values.len()) {
        return Err(error());
    }
    let mut operations = Vec::new();
    for value in values {
        let (id, version) = value.split_once('@').ok_or_else(error)?;
        if !(1..=100).contains(&id.len())
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            || !version.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(error());
        }
        let version = version
            .parse::<i64>()
            .ok()
            .filter(|&v| v > 0)
            .ok_or_else(error)?;
        let item = (id.to_owned(), version);
        if !operations.contains(&item) {
            operations.push(item);
        }
    }
    let output = text(m, "out");
    if output.trim().is_empty() || output.chars().any(char::is_control) {
        return Err(invalid());
    }
    Ok(Reference { operations, output })
}
fn files(m: &ArgMatches) -> Files {
    Files {
        input: text(m, "input-file"),
        body: owned(m, "body-file"),
    }
}
fn login(m: &ArgMatches) -> Login {
    Login {
        environment: text(m, "environment"),
        origin: owned(m, "origin"),
        system: string(m, "system").unwrap_or("platform-management").into(),
        no_browser: flag(m, "no-browser"),
    }
}
fn record(m: &ArgMatches) -> Result<Record> {
    let (name, m) = m.subcommand().ok_or_else(invalid)?;
    let action = match name {
        "list" => "list",
        "start" => "start",
        "resume" => "resume",
        "status" => "status",
        "results" => "results",
        "prepare" => "prepare",
        "inspect" => "inspect",
        "confirm" => "confirm",
        "dispatch" => "dispatch",
        _ => return Err(invalid()),
    };
    let page = if action == "results" {
        number(m, "page", 0)?
    } else {
        page(m)?
    };
    Ok(Record {
        action,
        profile: owned(m, "profile"),
        id: text(m, "id"),
        page,
        target: target(m)?,
        files: files(m),
        instruction: text(m, "instruction"),
        fingerprint: text(m, "fingerprint"),
    })
}
pub(super) fn platform(m: &ArgMatches) -> Result<Platform> {
    let (name, m) = m.subcommand().ok_or_else(invalid)?;
    let action = match name {
        "profiles" => Action::Profiles,
        "login" => Action::Login(login(m)),
        "check" => Action::Check,
        "sessions" => Action::Sessions(page(m)?),
        "revoke" => Action::Revoke(text(m, "session")),
        "logout" => Action::Logout,
        "catalog" => Action::Catalog(page(m)?),
        "views" => Action::Views(target(m)?),
        "call" => Action::Call(Call {
            target: target(m)?,
            files: files(m),
            path: text(m, "path"),
            query: text(m, "query"),
            view: owned(m, "view")
                .map(|v| v.parse().map_err(|_| invalid()))
                .transpose()?,
            object: owned(m, "object"),
        }),
        "search" => {
            let size = number(m, "page-size", 20)
                .ok()
                .filter(|v| (1..=100).contains(v))
                .ok_or_else(|| {
                    Failure::new("INVALID_ARGUMENT", 2, "--page-size 应为 1 到 100 的整数。")
                        .with_hint("省略 --page-size 时每页显示 20 条。")
                })?;
            Action::Search(Search {
                system: text(m, "system"),
                name: text(m, "name"),
                method: text(m, "method"),
                path: text(m, "path"),
                page: page(m)?,
                page_size: size,
            })
        }
        "reference" => Action::Reference(reference(m)?),
        "resolve" => Action::Resolve(target(m)?),
        "describe" => Action::Describe(target(m)?),
        "template" => Action::Template(
            target(m)?,
            Template {
                output: owned(m, "output"),
                overwrite_digest: owned(m, "overwrite-digest"),
            },
        ),
        "diagnose" => Action::Diagnose(Diagnostic {
            target: target(m)?,
            probe: flag(m, "probe"),
            files: files(m),
            scope: text(m, "scope"),
        }),
        "jobs" => Action::Jobs(record(m)?),
        "writes" => Action::Writes(record(m)?),
        "context" => {
            let (name, m) = m.subcommand().ok_or_else(invalid)?;
            let action = match name {
                "use" => "use",
                "show" => "show",
                "clear" => "clear",
                _ => return Err(invalid()),
            };
            let purpose = match string(m, "purpose") {
                Some("management") => "management",
                _ => "business",
            };
            return Ok(Platform {
                profile: None,
                action: Action::Context(Context {
                    action,
                    profile: owned(m, "profile"),
                    environment: text(m, "environment"),
                    purpose,
                }),
            });
        }
        "manage" => {
            let (name, m) = m.subcommand().ok_or_else(invalid)?;
            let (name, m) = match (name, m.subcommand()) {
                ("drafts", Some(("export", args))) => ("draft-export", args),
                ("drafts", Some(("put", args))) => ("draft-put", args),
                ("drafts", Some(("publish", args))) => ("draft-publish", args),
                ("drafts", Some(("enable", args))) => ("draft-enable", args),
                ("drafts", Some(("disable", args))) => ("draft-disable", args),
                ("drafts", Some(("offline", args))) => ("draft-offline", args),
                ("drafts", Some(("resume", args))) => ("draft-resume", args),
                ("drafts", Some(("delete", args))) => ("draft-delete", args),
                ("settings", Some(("show", args))) => ("settings-show", args),
                ("settings", Some(("update", args))) => ("settings-update", args),
                _ => (name, m),
            };
            let action = match name {
                "login" => "login",
                "check" => "check",
                "logout" => "logout",
                "capabilities" => "capabilities",
                "workspace" => "workspace",
                "settings-show" => "settings-show",
                "settings-update" => "settings-update",
                "draft-export" => "draft-export",
                "draft-put" => "draft-put",
                "draft-publish" => "draft-publish",
                "draft-enable" => "draft-enable",
                "draft-disable" => "draft-disable",
                "draft-offline" => "draft-offline",
                "draft-resume" => "draft-resume",
                "draft-delete" => "draft-delete",
                "systems" => "systems",
                "drafts" => "drafts",
                "versions" => "versions",
                "grants" => "grants",
                "audit" => "audit",
                "plan" => "plan",
                "inspect" => "inspect",
                "status" => "status",
                "apply" => "apply",
                _ => return Err(invalid()),
            };
            let request = Management {
                action,
                profile: owned(m, "profile"),
                login: if action == "login" {
                    Some(login(m))
                } else {
                    None
                },
                id: owned(m, "id"),
                page: if string(m, "page").is_some() {
                    Some(page(m)?)
                } else {
                    None
                },
                system: owned(m, "system"),
                manifest: text(m, "manifest"),
                digest: text(m, "digest"),
                request_id: owned(m, "request-id"),
                retry: flag(m, "retry"),
                query: owned(m, "query"),
                output: owned(m, "output"),
                input_file: owned(m, "input-file"),
                timeout_millis: string(m, "timeout-ms")
                    .map(str::parse)
                    .transpose()
                    .map_err(|_| Failure::new("INVALID_ARGUMENT", 2, "--timeout-ms 需要整数毫秒数。")
                        .with_hint("请输入 100 到 120000 的整数，不加单位。例如 3 秒写作 --timeout-ms 3000。"))?,
                confirmation: owned(m, "confirm"),
                channel: owned(m, "channel"),
            };
            return Ok(Platform {
                profile: None,
                action: Action::Manage(Box::new(request)),
            });
        }
        _ => return Err(invalid()),
    };
    Ok(Platform {
        profile: owned(m, "profile"),
        action,
    })
}
pub(super) fn native(operation: &str, m: &ArgMatches) -> Native {
    Native {
        install: operation == "install",
        check: flag(m, "check"),
        rollback: flag(m, "rollback"),
        prune: flag(m, "prune"),
        candidate: flag(m, "candidate"),
        online: flag(m, "online"),
        cached: flag(m, "cached"),
        package: owned(m, "package"),
        directory: owned(m, "directory"),
        sha256: owned(m, "sha256"),
        signer: owned(m, "signer"),
        minimum_version: owned(m, "minimum-version"),
    }
}
pub(super) fn skill(m: &ArgMatches) -> Result<Skill> {
    Ok(Skill {
        name: text(m, "name"),
        directory: owned(m, "directory").ok_or_else(invalid)?,
        check: flag(m, "check"),
        rollback: flag(m, "rollback"),
    })
}
