use serde_json::Value;
use std::process::Command;

fn invoke(args: &[&str]) -> (Value, i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_dt-cli"))
        .args(args)
        .output()
        .unwrap();
    (
        serde_json::from_slice(&out.stdout).unwrap(),
        out.status.code().unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[test]
fn root_help_discovers_current_platform_without_legacy_commands() {
    let (value, code, stderr) = invoke(&["help"]);
    assert_eq!(code, 0, "{value}");
    assert!(stderr.is_empty());
    let help = value["data"].to_string();
    for name in ["login", "call", "jobs", "writes", "manage", "skill"] {
        assert!(help.contains(name), "{name}: {help}");
    }
    for old in ["iam.workflow", "governed", "whoami", "auth login"] {
        assert!(!help.contains(old), "{old}: {help}");
    }
}

#[test]
fn management_guide_is_available_offline_as_json_and_markdown() {
    let (value, code, stderr) = invoke(&["manage", "guide"]);
    assert_eq!(code, 0, "{value}");
    assert!(stderr.is_empty());
    let guide = include_str!("../src/interface/management-guide.md");
    assert_eq!(value["data"]["markdown"], guide);
    let out = Command::new(env!("CARGO_BIN_EXE_dt-cli"))
        .args(["manage", "guide", "--format", "table"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap().trim_end(),
        guide.trim_end()
    );
}

#[test]
fn nested_help_and_format_positions_share_one_command_definition() {
    for args in [
        vec!["jobs"],
        vec!["manage"],
        vec!["writes", "prepare", "-h"],
        vec!["context", "use", "--help"],
        vec!["--format", "json", "call", "--help"],
        vec!["jobs", "status", "--format", "json", "--help"],
    ] {
        let (value, code, stderr) = invoke(&args);
        assert_eq!(code, 0, "{args:?}: {value}");
        assert!(stderr.is_empty());
        assert!(value["data"]["commands"].is_array());
    }
    let (call, _, _) = invoke(&["call", "--help"]);
    assert!(call["data"].to_string().contains("input-file"));
    for args in [
        vec!["manage", "settings", "show"],
        vec!["manage", "settings", "update"],
        vec!["manage", "drafts", "export"],
        vec!["manage", "drafts", "put"],
        vec!["manage", "drafts", "publish"],
        vec!["manage", "drafts", "enable"],
        vec!["manage", "drafts", "disable"],
        vec!["manage", "drafts", "offline"],
        vec!["manage", "drafts", "resume"],
        vec!["manage", "drafts", "delete"],
    ] {
        let scope = format!("dt-cli {}", args.join(" "));
        let mut help = args;
        help.push("--help");
        let (result, code, _) = invoke(&help);
        assert_eq!(code, 0);
        assert_eq!(result["data"]["scope"], scope);
    }
}
#[test]
fn rejected_legacy_and_sensitive_arguments_stay_offline_and_redacted() {
    for args in [
        vec![
            "login",
            "--profile",
            "dtp_cli_rt_sensitive-secret",
            "--environment",
            "prod",
        ],
        vec!["platform", "login"],
        vec!["auth", "login"],
        vec!["whoami"],
        vec!["workflow", "list"],
        vec!["tasks", "run"],
        vec!["intents", "invoke"],
        vec!["skill", "prepare"],
        vec!["call", "--token", "dtp_cli_at_sensitive-secret"],
        vec![
            "manage",
            "drafts",
            "put",
            "--system",
            "orders",
            "--input-file",
            "sensitive-secret",
        ],
        vec![
            "manage",
            "drafts",
            "put",
            "--system",
            "orders",
            "--id",
            "42:stg",
            "--new",
            "--input-file",
            "sensitive-secret",
        ],
        vec![
            "manage",
            "settings",
            "update",
            "--system",
            "orders",
            "--timeout-ms",
            "4500",
            "--token",
            "sensitive-secret",
        ],
        vec!["manage", "workspace", "--query", "sensitive-secret"],
        vec![
            "call",
            "--operation",
            "orders",
            "--version",
            "sensitive-secret",
            "--path",
            "/orders",
        ],
        vec![
            "writes",
            "prepare",
            "--operation",
            "orders",
            "--input-file",
            "sensitive-secret",
            "--instruction",
            "dtp_cli_rt_sensitive-secret",
            "--unexpected",
        ],
    ] {
        let (value, code, stderr) = invoke(&args);
        assert_eq!(code, 2, "{args:?}: {value}");
        assert!(!value.to_string().contains("sensitive-secret"));
        assert!(!stderr.contains("sensitive-secret"));
    }
}

#[test]
fn natural_help_and_version_mistakes_point_to_real_commands_not_an_api_contract() {
    for (args, replacement) in [
        (vec!["help", "manage"], vec!["manage", "--help"]),
        (vec!["--version"], vec!["version"]),
        (vec!["-V"], vec!["version"]),
    ] {
        let (result, exit, stderr) = invoke(&args);
        let error = &result["error"];
        assert_eq!(exit, 2, "{result}");
        assert_eq!(error["code"], "INVALID_ARGUMENT");
        assert_eq!(error["retryable"], false);
        assert!(stderr.is_empty());
        let hint = error["hint"].as_str().unwrap();
        assert!(
            hint.contains(&format!("dt-cli {}", replacement.join(" "))),
            "{result}"
        );
        assert!(!hint.contains("describe"));
        assert_eq!(invoke(&replacement).1, 0);
    }
    let (result, code, _) = invoke(&["describe", "--operation", "orders", "--version", "0"]);
    assert_eq!(code, 2);
    assert!(
        result["error"]["message"]
            .as_str()
            .unwrap()
            .contains("接口版本")
    );
}

#[test]
fn invalid_management_input_names_the_leaf_and_never_echoes_the_value() {
    for (command, args, kind, hint) in [
        (
            "manage login",
            vec![],
            "missing_required_argument",
            "--profile",
        ),
        (
            "manage workspace",
            vec!["--query", "sensitive-secret"],
            "missing_required_argument",
            "--system",
        ),
        (
            "manage settings show",
            vec![],
            "missing_required_argument",
            "--system",
        ),
        (
            "manage settings update",
            vec!["--system", "orders", "--timeout-ms"],
            "invalid_value",
            "--timeout-ms",
        ),
        (
            "manage drafts export",
            vec!["--id", "42:stg", "--system", "orders"],
            "missing_required_argument",
            "--output",
        ),
        (
            "manage drafts put",
            vec![
                "--input-file",
                "/private/sensitive-secret",
                "--system",
                "orders",
            ],
            "missing_required_argument",
            "--new",
        ),
        (
            "manage drafts put",
            vec![
                "--input-file",
                "/private/sensitive-secret",
                "--system",
                "orders",
                "--id",
                "42:stg",
                "--new",
            ],
            "conflicting_arguments",
            "二选一",
        ),
        (
            "manage drafts put",
            vec!["--sensitive-secret"],
            "unknown_argument",
            "--input-file",
        ),
    ] {
        let mut full = vec!["--format", "json"];
        full.extend(command.split_whitespace());
        full.extend(args);
        let (result, exit, stderr) = invoke(&full);
        let error = &result["error"];
        assert_eq!(exit, 2, "{result}");
        assert_eq!(
            error["details"]["scope"],
            format!("dt-cli {command}"),
            "{result}"
        );
        assert_eq!(error["details"]["argumentKind"], kind);
        assert!(error["hint"].as_str().unwrap().contains(hint), "{result}");
        assert!(!result.to_string().contains("sensitive-secret"));
        assert!(stderr.is_empty());
    }
}

#[test]
fn numeric_errors_name_units_and_bounds_without_exposing_inputs() {
    for (args, field, range) in [
        (
            vec!["manage", "workspace", "--page", "0"],
            "--page",
            "100000",
        ),
        (vec!["search", "--page-size", "101"], "--page-size", "100"),
        (
            vec![
                "manage",
                "settings",
                "update",
                "--system",
                "orders",
                "--timeout-ms",
                "sensitive-secret",
            ],
            "--timeout-ms",
            "120000",
        ),
    ] {
        let (result, code, stderr) = invoke(&args);
        assert_eq!(code, 2);
        let error = result["error"].to_string();
        assert!(error.contains(field) && error.contains(range));
        assert!(!error.contains("sensitive-secret"));
        assert!(stderr.is_empty());
    }
}
