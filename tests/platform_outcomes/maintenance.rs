//! 真实二进制 + 本机合成管理服务。不接入 IAM、真实业务或任何发布系统。
#[path = "maintenance_fixture.rs"]
mod fixture;
use fixture::{Fixture, contract};
use serde_json::{Value, json};
use std::fs;

const UPDATE: &[&str] = &[
    "settings",
    "update",
    "--system",
    "orders",
    "--timeout-ms",
    "4500",
];

fn confirm<'a>(args: &[&'a str], digest: &'a str) -> Vec<&'a str> {
    [args, &["--confirm", digest]].concat()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scoped_workspace_lists_only_one_page_or_one_system_with_no_route_or_business_credentials()
{
    let f = Fixture::start().await;
    let list = f.invoke(&["workspace"], 0);
    assert_eq!(list["data"]["items"][0]["authority"], "MAINTAINER");
    assert_eq!(list["data"]["items"][0]["id"], "orders:fixture");
    assert!(!list.to_string().contains("upstreamBaseUrl"));
    assert_eq!(
        f.state().calls,
        ["GET /platform/management/systems?page=1&pageSize=20"]
    );
    let detail = f.invoke(
        &["workspace", "--system", "orders", "--query", "order-read"],
        0,
    );
    assert_eq!(detail["data"]["items"][0]["id"], "42:fixture");
    assert_eq!(detail["data"]["attention"]["unpublishedCount"], 1);
    assert_eq!(
        f.state().calls[2],
        "GET /platform/management/drafts?systemEnvironmentId=orders%3Afixture&page=1&pageSize=20&q=order-read"
    );
    let table = f.table(&["workspace", "--system", "orders:fixture"]);
    assert!(table.contains("草稿编号") && table.contains("42:fixture") && table.contains("订单"));
    assert!(!table.contains("upstreamBaseUrl"));
    assert_eq!(
        f.invoke(&["systems"], 0)["data"]["items"][0]["authority"],
        "MAINTAINER"
    );
    assert_eq!(
        f.invoke(&["drafts", "--system", "orders:fixture"], 0)["data"]["items"][0]["apiId"],
        42
    );
    assert_eq!(
        f.invoke(&["drafts", "--id", "42:fixture"], 0)["data"]["revision"],
        3
    );
    assert!(f.state().writes.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn management_queries_use_the_session_environment_and_explain_invalid_draft_ids() {
    let f = Fixture::start().await;
    for command in ["drafts", "versions", "grants"] {
        for id in ["op_order_read", "42:prod"] {
            let result = f.invoke(&[command, "--id", id], 2);
            assert_eq!(result["error"]["code"], "MANAGEMENT_SCOPE_MISMATCH");
        }
    }
    f.invoke(&["systems", "--id", "orders:prod"], 2);
    assert!(f.state().calls.is_empty());
    let system = f.invoke(&["systems", "--id", "orders"], 0);
    assert_eq!(system["data"]["id"], "orders:fixture");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restricted_sources_keep_the_server_code_without_echoing_private_details() {
    let f = Fixture::start().await;
    f.state().deny = Some((422, "SOURCE_NOT_ALLOWED"));
    let result = f.invoke(&["systems"], 2);
    assert_eq!(result["error"]["code"], "SOURCE_NOT_ALLOWED");
    assert_eq!(result["error"]["details"]["code"], "SOURCE_NOT_ALLOWED");
    assert!(
        result["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("allowedOrigins")
    );
    assert!(!result.to_string().contains("sensitive-secret"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_preview_binds_exact_session_configuration_and_value_without_automatic_write() {
    let f = Fixture::start().await;
    let show = f.invoke(&["settings", "show", "--system", "orders"], 0);
    assert_eq!(show["data"]["timeoutMillis"], 2000);
    assert!(!show.to_string().contains("authenticationMode"));
    let preview = f.invoke(UPDATE, 0);
    assert_eq!(preview["data"]["state"], "PREVIEW");
    let digest = preview["data"]["confirmationDigest"].as_str().unwrap();
    assert_eq!(digest.len(), 64);
    let mut other_user = confirm(UPDATE, digest);
    other_user.extend(["--profile", "alternate"]);
    assert_eq!(
        f.invoke(&other_user, 2)["error"]["code"],
        "MANAGEMENT_CONFIRMATION_CHANGED"
    );
    let mut other_value = confirm(UPDATE, digest);
    other_value[5] = "4501";
    assert_eq!(
        f.invoke(&other_value, 2)["error"]["code"],
        "MANAGEMENT_CONFIRMATION_CHANGED"
    );
    f.state().system["configurationDigest"] = json!("c".repeat(64));
    assert_eq!(
        f.invoke(&confirm(UPDATE, digest), 2)["error"]["code"],
        "MANAGEMENT_CONFIRMATION_CHANGED"
    );
    f.state().system["configurationDigest"] = json!("a".repeat(64));
    assert!(f.state().writes.is_empty());
    let saved = f.invoke(&confirm(UPDATE, digest), 0);
    assert_eq!(saved["data"]["state"], "SAVED");
    assert_eq!(saved["data"]["system"]["timeoutMillis"], 4500);
    assert_eq!(f.invoke(UPDATE, 0)["data"]["state"], "UNCHANGED");
    assert_eq!(
        f.state().writes,
        [json!({"expectedDigest":"a".repeat(64),"timeoutMillis":4500})]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_reject_wrong_environment_old_backend_and_systems_with_release_history() {
    let f = Fixture::start().await;
    for (index, value) in [
        (3, "orders:prod"),
        (3, "orders:fixture:fixture"),
        (5, "99"),
        (5, "120001"),
    ] {
        let mut args = UPDATE.to_vec();
        args[index] = value;
        f.invoke(&args, 2);
    }
    let invalid = f.invoke(&confirm(UPDATE, "sensitive-secret"), 2);
    assert!(
        invalid["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("confirmationDigest")
    );
    let invalid_query = f.invoke(&["workspace", "--system", "orders", "--query", "  "], 2);
    assert!(
        invalid_query["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--query")
    );
    assert!(f.state().calls.is_empty());
    f.state().system["settingsEditable"] = json!(false);
    let blocked = f.invoke(UPDATE, 2);
    assert_eq!(blocked["error"]["code"], "SYSTEM_SETTINGS_REQUIRE_RELEASE");
    assert_eq!(
        blocked["error"]["details"]["nextAction"],
        "COORDINATE_RELEASE"
    );
    f.state()
        .system
        .as_object_mut()
        .unwrap()
        .remove("settingsEditable");
    assert_eq!(
        f.invoke(UPDATE, 6)["error"]["code"],
        "MANAGEMENT_FEATURE_UNAVAILABLE"
    );
    assert!(f.state().writes.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn draft_export_edit_recheck_and_save_preserve_revision_and_never_publish() {
    let f = Fixture::start().await;
    let path = f.root.path().join("edit.json");
    let file = path.to_str().unwrap();
    let export = [
        "drafts",
        "export",
        "--system",
        "orders",
        "--id",
        "42:fixture",
        "--output",
        file,
    ];
    let edit = [
        "drafts",
        "put",
        "--system",
        "orders",
        "--id",
        "42:fixture",
        "--input-file",
        file,
    ];
    f.invoke(&export, 0);
    let mut input: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(input["expectedRevision"], 3);
    assert_eq!(input["contract"], contract());
    assert_eq!(f.invoke(&edit, 0)["data"]["state"], "UNCHANGED");
    input["contract"]["title"] = json!("按编号查询");
    fs::write(&path, input.to_string()).unwrap();
    assert_eq!(f.invoke(&export, 2)["error"]["code"], "DRAFT_FILE_EXISTS");
    assert_eq!(fs::read_to_string(&path).unwrap(), input.to_string());
    let preview = f.invoke(&edit, 0);
    assert_eq!(preview["data"]["change"]["changedFields"], json!(["title"]));
    assert_eq!(preview["data"]["change"]["previous"]["title"], "查询订单");
    assert_eq!(preview["data"]["change"]["title"], "按编号查询");
    let digest = preview["data"]["confirmationDigest"].as_str().unwrap();
    let save = confirm(&edit, digest);
    fs::write(&path, input.to_string().replace("按编号查询", "核对后修改")).unwrap();
    assert_eq!(
        f.invoke(&save, 2)["error"]["code"],
        "MANAGEMENT_CONFIRMATION_CHANGED"
    );
    fs::write(&path, input.to_string()).unwrap();
    f.state().draft["revision"] = json!(4);
    let stale = f.invoke(&save, 2);
    assert_eq!(stale["error"]["code"], "DRAFT_CHANGED");
    let hint = stale["error"]["hint"].as_str().unwrap();
    assert!(
        hint.contains("dt-cli manage drafts export --system") && hint.contains("expectedRevision")
    );
    f.state().draft["revision"] = json!(3);
    assert!(f.state().writes.is_empty());
    let result = f.invoke(&save, 0);
    assert_eq!(result["data"]["state"], "SAVED");
    assert_eq!(result["data"]["draft"]["revision"], 4);
    assert_eq!(result["data"]["draft"]["publishedVersion"], 0);
    assert_eq!(f.state().writes, [input]);
    assert!(
        f.state()
            .calls
            .iter()
            .all(|c| c.starts_with("GET ") || c == "PUT /platform/management/drafts")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn draft_create_is_explicit_and_rejects_extra_fields_without_writes() {
    let f = Fixture::start().await;
    let path = f.root.path().join("create.json");
    let new = [
        "drafts",
        "put",
        "--system",
        "orders",
        "--new",
        "--input-file",
        path.to_str().unwrap(),
    ];
    let mut input = json!({"systemEnvironmentId":"orders:fixture","expectedRevision":0,
                            "contract":contract(),"classificationConfirmed":false});
    input["contract"]["operationId"] = json!("new-order-read");
    for (key, value) in [
        ("/contract/systemId", json!("other")),
        ("/expectedRevision", json!(1)),
        ("/contract/operationVersion", json!(1)),
    ] {
        let mut bad = input.clone();
        *bad.pointer_mut(key).unwrap() = value;
        fs::write(&path, bad.to_string()).unwrap();
        f.invoke(&new, 2);
    }
    let mut bad = input.clone();
    bad["contract"]["limits"]["another"] = json!("sensitive-secret");
    fs::write(&path, bad.to_string()).unwrap();
    assert_eq!(
        f.invoke(&new, 2)["error"]["code"],
        "MANAGEMENT_INPUT_INVALID"
    );
    fs::write(
        &path,
        input
            .to_string()
            .replace("查询订单", "dtp_mgmt_at_sensitive-secret"),
    )
    .unwrap();
    assert_eq!(
        f.invoke(&new, 2)["error"]["code"],
        "MANAGEMENT_SECRET_FORBIDDEN"
    );
    fs::write(&path, input.to_string()).unwrap();
    let preview = f.invoke(&new, 0);
    let digest = preview["data"]["confirmationDigest"].as_str().unwrap();
    assert_eq!(preview["data"]["action"], "CREATE_DRAFT");
    assert!(f.state().writes.is_empty());
    let result = f.invoke(&confirm(&new, digest), 0);
    assert_eq!(result["data"]["draft"]["id"], "43:fixture");
    assert_eq!(result["data"]["draft"]["revision"], 1);
    assert_eq!(f.state().writes, [input]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn management_denials_are_actionable_and_do_not_fall_back_to_business_login_or_other_systems()
{
    let f = Fixture::start().await;
    for (http, code) in [
        (401, "AUTH_REQUIRED"),
        (403, "AUTH_DENIED"),
        (404, "SYSTEM_NOT_FOUND"),
        (404, "DRAFT_NOT_FOUND"),
    ] {
        f.state().deny = Some((http, code));
        let result = f.invoke(UPDATE, 4);
        assert_eq!(result["error"]["code"], code);
        assert_eq!(result["error"]["details"]["httpStatus"], http);
        assert_eq!(result["meta"]["recovery"]["purpose"], "management");
        if http == 401 {
            assert_eq!(
                result["meta"]["recovery"]["actions"][0]["argv"][1],
                "manage"
            );
        }
    }
    assert_eq!(f.state().calls.len(), 4);
    assert!(f.state().writes.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn late_conflicts_are_reported_once_without_rebasing_or_retrying() {
    let f = Fixture::start().await;
    let preview = f.invoke(UPDATE, 0);
    let save = confirm(
        UPDATE,
        preview["data"]["confirmationDigest"].as_str().unwrap(),
    );
    for (index, code) in [
        "SYSTEM_CONFIGURATION_CHANGED",
        "SYSTEM_SETTINGS_REQUIRE_RELEASE",
    ]
    .iter()
    .enumerate()
    {
        f.state().write_error = Some((409, code));
        let result = f.invoke(&save, 2);
        assert_eq!(result["error"]["code"], *code);
        assert_eq!(result["error"]["details"]["httpStatus"], 409);
        assert_eq!(result["error"]["retryable"], false);
        assert_eq!(f.state().writes.len(), index + 1);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lost_or_mismatched_save_receipt_only_offers_a_scoped_read() {
    for lost in [true, false] {
        let f = Fixture::start().await;
        let preview = f.invoke(UPDATE, 0);
        f.state().lost_response = lost;
        f.state().wrong_target = !lost;
        let result = f.invoke(
            &confirm(
                UPDATE,
                preview["data"]["confirmationDigest"].as_str().unwrap(),
            ),
            5,
        );
        assert_eq!(result["error"]["code"], "MANAGEMENT_RESULT_UNKNOWN");
        assert_eq!(result["error"]["retryable"], false);
        let argv = result["meta"]["recovery"]["actions"][0]["argv"]
            .as_array()
            .unwrap();
        let args: Vec<_> = argv.iter().skip(1).map(|v| v.as_str().unwrap()).collect();
        assert_eq!(&args[0..3], &["manage", "settings", "show"]);
        let (read, code) = super::run(f.root.path(), &args);
        assert_eq!(code, 0);
        assert_eq!(read["data"]["timeoutMillis"], 4500);
        assert_eq!(f.state().writes.len(), 1);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn new_draft_unknown_result_recovers_by_operation_in_the_original_system() {
    let f = Fixture::start().await;
    let path = f.root.path().join("draft.json");
    let new = [
        "drafts",
        "put",
        "--system",
        "orders",
        "--new",
        "--input-file",
        path.to_str().unwrap(),
    ];
    let mut input = json!({"systemEnvironmentId":"orders:fixture","expectedRevision":0,
        "contract":contract(),"classificationConfirmed":false});
    input["contract"]["operationId"] = json!("order-new");
    fs::write(&path, input.to_string()).unwrap();
    let preview = f.invoke(&new, 0);
    let save = confirm(
        &new,
        preview["data"]["confirmationDigest"].as_str().unwrap(),
    );
    f.state().lost_response = true;
    let lost = f.invoke(&save, 5);
    assert_eq!(lost["error"]["code"], "MANAGEMENT_RESULT_UNKNOWN");
    let argv = lost["meta"]["recovery"]["actions"][0]["argv"]
        .as_array()
        .unwrap();
    let args: Vec<_> = argv.iter().skip(1).map(|v| v.as_str().unwrap()).collect();
    assert_eq!(
        args,
        [
            "manage",
            "workspace",
            "--query=order-new",
            "--system=orders:fixture",
            "--profile=manager"
        ]
    );
    let (read, code) = super::run(f.root.path(), &args);
    assert_eq!(code, 0);
    assert_eq!(read["data"]["items"][0]["operationId"], "order-new");
    assert_eq!(f.state().writes.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wrong_draft_or_late_delegation_change_never_saves_under_a_different_scope() {
    let f = Fixture::start().await;
    let path = f.root.path().join("draft.json");
    let edit = [
        "drafts",
        "put",
        "--system",
        "orders",
        "--id",
        "42:fixture",
        "--input-file",
        path.to_str().unwrap(),
    ];
    let mut input = json!({"systemEnvironmentId":"orders:fixture","expectedRevision":3,
        "contract":contract(),"classificationConfirmed":false});
    input["contract"]["operationId"] = json!("different");
    fs::write(&path, input.to_string()).unwrap();
    assert_eq!(
        f.invoke(&edit, 2)["error"]["code"],
        "MANAGEMENT_SCOPE_MISMATCH"
    );
    input["contract"]["operationId"] = json!("order-read");
    fs::write(&path, input.to_string()).unwrap();
    let preview = f.invoke(&edit, 0);
    let save = confirm(
        &edit,
        preview["data"]["confirmationDigest"].as_str().unwrap(),
    );
    f.state().system["authority"] = json!("OWNER");
    assert_eq!(
        f.invoke(&save, 2)["error"]["code"],
        "MANAGEMENT_CONFIRMATION_CHANGED"
    );
    f.state().system["authority"] = json!("MAINTAINER");
    f.state().draft["systemEnvironmentId"] = json!("other:fixture");
    assert_eq!(
        f.invoke(&save, 2)["error"]["code"],
        "MANAGEMENT_SCOPE_MISMATCH"
    );
    assert!(f.state().writes.is_empty());
    f.state().draft["systemEnvironmentId"] = json!("orders:fixture");
    f.state().write_error = Some((409, "DRAFT_CHANGED"));
    let conflict = f.invoke(&save, 2);
    assert_eq!(conflict["error"]["code"], "DRAFT_CHANGED");
    assert_eq!(conflict["error"]["details"]["nextAction"], "REVIEW_DRAFT");
    assert!(
        conflict["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("--output <新文件>")
    );
    assert_eq!(f.state().writes.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn management_recovery_never_substitutes_the_business_session_or_repeats_private_values() {
    let f = Fixture::start().await;
    for (args, code, expected, advice) in [
        (
            vec!["manage", "workspace"],
            2,
            "PLATFORM_CONTEXT_REQUIRED",
            "--purpose management",
        ),
        (
            vec!["manage", "workspace", "--profile", "missing"],
            2,
            "PROFILE_NOT_CONFIGURED",
            "dt-cli manage login",
        ),
        (
            vec![
                "context",
                "use",
                "--purpose",
                "management",
                "--profile",
                "manager",
                "--environment",
                "prod",
            ],
            2,
            "PLATFORM_CONTEXT_ENVIRONMENT_MISMATCH",
            "dt-cli manage check",
        ),
        (
            vec![
                "manage",
                "login",
                "--profile",
                "manager",
                "--environment",
                "/private/sensitive-secret",
            ],
            2,
            "INVALID_ARGUMENT",
            "--environment stg",
        ),
        (
            vec!["manage", "login", "--profile", "/private/sensitive-secret"],
            2,
            "INVALID_ARGUMENT",
            "--profile",
        ),
        (
            vec![
                "manage",
                "status",
                "--id",
                "/private/sensitive-secret",
                "--profile",
                "manager",
            ],
            2,
            "INVALID_ARGUMENT",
            "--help",
        ),
    ] {
        let (value, exit) = super::run(f.root.path(), &args);
        assert_eq!(exit, code);
        assert_eq!(value["error"]["code"], expected);
        assert!(
            value["error"]["hint"].as_str().unwrap().contains(advice),
            "{value}"
        );
        assert_eq!(value["meta"]["recovery"]["purpose"], "management");
        assert_eq!(
            value["meta"]["recovery"]["actions"][0]["argv"],
            json!(["dt-cli", "manage", "--help"])
        );
        assert!(!value.to_string().contains("sensitive-secret"));
    }
    let (value, exit) = super::run(
        f.root.path(),
        &[
            "login",
            "--profile",
            "missing",
            "--environment",
            "/private/sensitive-secret",
        ],
    );
    assert_eq!(exit, 2);
    assert!(!value.to_string().contains("sensitive-secret"));
    assert!(f.state().calls.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn draft_file_errors_distinguish_io_size_json_and_revision_without_exposing_paths() {
    let f = Fixture::start().await;
    let path = f.root.path().join("sensitive-secret.json");
    let input = path.to_str().unwrap();
    let new = [
        "drafts",
        "put",
        "--system",
        "orders",
        "--new",
        "--input-file",
        input,
    ];
    let check = |text: &str| {
        let result = f.invoke(&new, 2);
        assert_eq!(result["error"]["code"], "MANAGEMENT_INPUT_INVALID");
        assert!(result["error"].to_string().contains(text), "{result}");
        assert!(!result.to_string().contains(f.root.path().to_str().unwrap()));
    };
    check("找不到");
    fs::write(&path, "{").unwrap();
    check("完整有效的 JSON");
    fs::write(&path, "{}").unwrap();
    check("字段");
    fs::File::create(&path)
        .unwrap()
        .set_len(3 * 1024 * 1024 + 1)
        .unwrap();
    check("3 MiB");
    let mut draft = json!({"systemEnvironmentId":"orders:fixture","expectedRevision":3,"contract":contract(),"classificationConfirmed":true});
    fs::write(&path, draft.to_string()).unwrap();
    let wrong_mode = f.invoke(&new, 2);
    assert_eq!(wrong_mode["error"]["code"], "MANAGEMENT_SCOPE_MISMATCH");
    assert!(
        wrong_mode["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("expectedRevision")
    );
    draft["expectedRevision"] = json!(0);
    draft["contract"]["effect"] = Value::Null;
    fs::write(&path, draft.to_string()).unwrap();
    check("classificationConfirmed");
    let invalid_output = f.root.path().join("sensitive-secret/missing.json");
    let export = f.invoke(
        &[
            "drafts",
            "export",
            "--system",
            "orders",
            "--id",
            "42:fixture",
            "--output",
            invalid_output.to_str().unwrap(),
        ],
        1,
    );
    assert_eq!(export["error"]["code"], "LOCAL_STATE_UNAVAILABLE");
    assert!(
        export["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--output")
    );
    assert!(
        !export["error"]["message"]
            .as_str()
            .unwrap()
            .contains("账号")
    );
    assert!(f.state().writes.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_change_does_not_request_confirmation_or_bypass_the_published_system_guard() {
    let f = Fixture::start().await;
    let mut same = UPDATE.to_vec();
    same[5] = "2000";
    let result = f.invoke(&same, 0);
    assert_eq!(result["data"]["state"], "UNCHANGED");
    assert!(result["data"].get("confirmationDigest").is_none());
    assert!(
        result["data"]["hint"]
            .as_str()
            .unwrap()
            .contains("无需 --confirm")
    );
    f.state().system["settingsEditable"] = json!(false);
    let blocked = f.invoke(&same, 2);
    assert_eq!(blocked["error"]["code"], "SYSTEM_SETTINGS_REQUIRE_RELEASE");
    assert!(
        !blocked["error"]["message"]
            .as_str()
            .unwrap()
            .contains("会影响")
    );
    assert!(
        blocked["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("settings show --system")
    );
    assert_eq!(
        blocked["error"]["details"]["nextAction"],
        "COORDINATE_RELEASE"
    );
    assert!(f.state().writes.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn owner_previews_each_lifecycle_action_then_confirms_once_even_after_lost_reply() {
    let f = Fixture::start().await;
    f.state().system["authority"] = json!("OWNER");
    for (name, channel) in [
        ("publish", None),
        ("enable", Some("internal")),
        ("disable", Some("external")),
        ("offline", None),
        ("resume", None),
        ("delete", None),
    ] {
        let mut args = vec![
            "drafts",
            name,
            "--system",
            "orders:fixture",
            "--id",
            "42:fixture",
        ];
        if let Some(c) = channel {
            args.extend(["--channel", c]);
        }
        let plan = f.invoke(&args, 0);
        let s = &plan["data"]["snapshot"];
        assert_eq!(s["action"], name.to_uppercase());
        assert_eq!(
            s["channel"],
            channel.map_or(Value::Null, |c| json!(c.to_uppercase()))
        );
        assert_eq!(s["systemEnvironmentId"], "orders:fixture");
        assert_eq!(s["draftId"], "42:fixture");
        assert!(f.state().writes.is_empty());
    }
    let id = "P".repeat(43);
    let digest = "f".repeat(64);
    let apply = ["apply", "--id", &id, "--digest", &digest];
    assert_eq!(
        f.invoke(&["apply", "--id", &id, "--digest", &"a".repeat(64)], 2)["error"]["code"],
        "PLAN_DIGEST_MISMATCH"
    );
    assert!(f.state().writes.is_empty());
    f.state().lost_response = true;
    assert_eq!(f.invoke(&apply, 0)["data"]["state"], "APPLIED");
    assert_eq!(f.invoke(&apply, 0)["data"]["state"], "APPLIED");
    assert_eq!(f.state().writes.len(), 1);
    assert_eq!(
        f.invoke(&["status", "--id", &id], 0)["data"]["state"],
        "APPLIED"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lifecycle_preview_rejects_old_server_wrong_scope_stale_authority_or_not_ready() {
    let f = Fixture::start().await;
    let args = [
        "drafts",
        "delete",
        "--system",
        "orders",
        "--id",
        "42:fixture",
    ];
    f.invoke(
        &[
            "drafts",
            "delete",
            "--system",
            "orders:prod",
            "--id",
            "42:fixture",
        ],
        2,
    );
    f.invoke(
        &[
            "drafts",
            "enable",
            "--system",
            "orders",
            "--id",
            "42:fixture",
        ],
        2,
    );
    assert!(f.state().calls.is_empty());
    f.state().lifecycle_supported = false;
    assert_eq!(
        f.invoke(&args, 6)["error"]["code"],
        "MANAGEMENT_FEATURE_UNAVAILABLE"
    );
    assert_eq!(f.state().calls.len(), 1);
    f.state().lifecycle_supported = true;
    assert_eq!(f.invoke(&args, 4)["error"]["code"], "AUTH_DENIED");
    f.state().system["authority"] = json!("OWNER");
    f.state().wrong_target = true;
    f.invoke(&args, 5);
    f.state().wrong_target = false;
    f.state().lifecycle_blocked = true;
    assert_eq!(f.invoke(&args, 0)["data"]["state"], "NOT_READY");
    let apply = [
        "apply",
        "--id",
        &"P".repeat(43),
        "--digest",
        &"f".repeat(64),
    ];
    assert_eq!(f.invoke(&apply, 2)["error"]["code"], "PLAN_NOT_READY");
    f.state().lifecycle_blocked = false;
    f.invoke(&args, 0);
    f.state().system["authority"] = json!("MAINTAINER");
    assert_eq!(f.invoke(&apply, 4)["error"]["code"], "AUTH_DENIED");
    assert!(f.state().writes.is_empty());
}
