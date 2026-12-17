//! 只从固定错误类别和命令树生成提示，不回显参数、路径、clap 报文或请求正文。
use super::{scope, tree};
use crate::output::{Details, Failure, invalid};
use clap::error::ErrorKind;

pub(super) fn rejected(kind: ErrorKind, args: &[String]) -> Failure {
    // ignore_errors 必须在构建命令树之前传入，否则嵌套命令的错误只会定位到 manage。
    // 这次解析只用于诊断，绝不执行部分解析的命令。
    let command = tree::build(true)
        .try_get_matches_from(args)
        .ok()
        .as_ref()
        .map(scope)
        .unwrap_or_else(|| "dt-cli".into());
    let (argument_kind, message) = match kind {
        ErrorKind::MissingRequiredArgument => ("missing_required_argument", "缺少必填参数。"),
        ErrorKind::ArgumentConflict => ("conflicting_arguments", "参数重复或不能同时使用。"),
        ErrorKind::UnknownArgument => ("unknown_argument", "此命令不接受该参数或多余的输入。"),
        ErrorKind::InvalidSubcommand => ("unknown_command", "没有这个子命令。"),
        ErrorKind::InvalidValue => ("invalid_value", "参数缺少值或取值无效。"),
        _ => ("invalid_argument", "命令或参数格式不正确。"),
    };
    let mut failure = invalid();
    failure.message = message;
    failure.hint = match command.as_str() {
        "dt-cli" if matches!(args.get(1).map(String::as_str), Some("--version" | "-V")) => {
            "查看客户端版本请用 dt-cli version。"
        }
        "dt-cli help" if args.get(2).is_some_and(|v| v == "manage") => {
            "查看管理命令请用 dt-cli manage --help。更具体的帮助可在子命令后加 --help。"
        }
        "dt-cli help" => "把 --help 放在命令末尾，例如 dt-cli manage --help。",
        "dt-cli manage login" => {
            "用 dt-cli manage login --profile <名称> --environment <环境>。测试选 stg，正式选 prod。"
        }
        "dt-cli manage workspace" => {
            "可用 dt-cli manage workspace 查看系统。检索接口请用 dt-cli manage workspace --system <系统> --query <关键词>。"
        }
        "dt-cli manage settings show" => {
            "用 dt-cli manage settings show --system <系统> 查看设置。"
        }
        "dt-cli manage settings update" => {
            "预览请用 dt-cli manage settings update --system <系统> --timeout-ms <毫秒>，取值 100 到 120000。"
        }
        "dt-cli manage drafts" => {
            "列表用 dt-cli manage drafts --system <系统>，详情用 dt-cli manage drafts --id <编号:环境>。导出或保存时，把参数放在 export 或 put 之后。"
        }
        "dt-cli manage drafts export" => {
            "用 dt-cli manage drafts export --system <系统> --id <编号:环境> --output <新文件>。"
        }
        "dt-cli manage drafts put" => {
            "dt-cli manage drafts put 需要 --system <系统> 和 --input-file <文件>。编辑用 --id <编号:环境>，新建用 --new，二选一。"
        }
        "dt-cli manage" | "dt-cli manage settings" => {
            "用 dt-cli manage --help 查看管理命令和参数。"
        }
        "dt-cli login" => {
            "用 dt-cli login --profile <名称> --environment <环境>。测试选 stg，正式选 prod。"
        }
        "dt-cli" => "用 dt-cli help 查看命令。--format 支持 json 或 table。",
        _ => "在对应命令后加 --help 查看参数和用法，命令名见 error.details.scope。",
    };
    failure.details = Some(Box::new(Details {
        argument_kind: Some(argument_kind.into()),
        scope: Some(command),
        ..Default::default()
    }));
    failure
}
