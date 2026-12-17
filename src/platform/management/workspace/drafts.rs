//! 草稿文件与管理传输采用同一份具名请求。导出不覆盖，提交保留原始字节供服务端严格解码。
use super::super::model::Definition;
use super::{Checked, Draft, Failure, System, Value, scope_error, serialize};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::Path,
};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct DraftRequest {
    pub system_environment_id: String,
    pub expected_revision: u64,
    pub contract: Definition,
    pub classification_confirmed: bool,
}

fn input_error() -> Failure {
    Failure::new("MANAGEMENT_INPUT_INVALID", 2, "草稿 JSON 不符合要求，可能缺少字段、包含未知或重复字段，或字段类型不对。")
        .with_hint("请对照 dt-cli manage drafts export 导出的 JSON 核对字段名和类型，不要直接提交列表或查询结果。")
}

fn file_error(error: std::io::Error) -> Failure {
    let message = match error.kind() {
        std::io::ErrorKind::NotFound => "找不到 --input-file 指定的草稿文件。",
        std::io::ErrorKind::PermissionDenied => "没有权限读取 --input-file 指定的草稿文件。",
        _ => "无法读取 --input-file 指定的草稿文件。",
    };
    Failure::new("MANAGEMENT_INPUT_INVALID", 2, message)
        .with_hint("请核对路径和读取权限。相对路径从运行命令时所在的目录开始。")
}

fn export_error() -> Failure {
    Failure::new(
        "LOCAL_STATE_UNAVAILABLE",
        1,
        "无法将草稿写入 --output 指定的文件。",
    )
    .with_hint("请选择已存在且可写的目录，检查剩余空间，并为 --output 指定新文件名。")
}

const LIMIT: u64 = 3 * 1024 * 1024;
fn too_large() -> Failure {
    Failure::new(
        "MANAGEMENT_INPUT_INVALID",
        2,
        "草稿文件超过 3 MiB，未继续。",
    )
    .with_hint("请核对草稿大小和模板内容，保留完整契约，不要截断文件。")
}

fn checked_bytes(path: &str) -> Checked<Vec<u8>> {
    let info = std::fs::symlink_metadata(path).map_err(file_error)?;
    if !info.is_file() {
        return Err(
            Failure::new("MANAGEMENT_INPUT_INVALID", 2, "--input-file 不是普通文件。")
                .with_hint("请选择实际的草稿 JSON 文件，不能使用目录或符号链接。")
                .into(),
        );
    }
    if info.len() > LIMIT {
        return Err(too_large().into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(file_error)?;
    if bytes.len() as u64 > LIMIT {
        return Err(too_large().into());
    }
    Ok(bytes)
}

// 共享的业务契约模型允许新增响应字段；管理写入不得静默丢弃嵌套请求字段。
// 仅在传输边界对照 JSON 键，字段值、类型和重复键由具名反序列化验证。
fn known_fields(input: &Value, typed: &Value) -> bool {
    match input {
        Value::Object(map) => map.iter().all(|(key, value)| {
            (key == "sse" && value.is_null() && typed.get("contractSchemaVersion").is_some())
                || typed.get(key).is_some_and(|v| known_fields(value, v))
        }),
        Value::Array(values) => values
            .iter()
            .enumerate()
            .all(|(i, item)| known_fields(item, &typed[i])),
        _ => true,
    }
}

fn no_credentials(bytes: &[u8]) -> Checked<()> {
    let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    if [
        "dtp_mgmt_",
        "dtp_cli_",
        "dtp_at_",
        "dtp_rt_",
        "bearer ",
        "basic ",
        "private key-----",
    ]
    .iter()
    .any(|marker| text.contains(marker))
    {
        return Err(Failure::new(
            "MANAGEMENT_SECRET_FORBIDDEN",
            2,
            "草稿中疑似包含认证材料，已停止处理。",
        )
        .with_hint("移除令牌、密钥和认证头，只保留字段定义和占位符。")
        .into());
    }
    Ok(())
}

pub(super) fn read(path: &str, system: &System, is_new: bool) -> Checked<(DraftRequest, Vec<u8>)> {
    let bytes = checked_bytes(path)?;
    let request: DraftRequest = serde_json::from_slice(&bytes).map_err(|e| {
        if e.is_syntax() || e.is_eof() {
            Failure::new("MANAGEMENT_INPUT_INVALID", 2, "草稿不是完整有效的 JSON。")
                .with_hint("检查 --input-file 中的引号、逗号、括号和文件是否完整，不能包含注释。")
        } else {
            input_error()
        }
    })?;
    let typed = serialize(&request)?;
    no_credentials(&serde_json::to_vec(&typed).map_err(|_| input_error())?)?;
    let input = serde_json::from_slice(&bytes).map_err(|_| input_error())?;
    let c = &request.contract;
    if !known_fields(&input, &typed) {
        return Err(input_error().into());
    }
    if !(1..=100).contains(&c.operation_id.len())
        || !c
            .operation_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return Err(input_error()
            .with_hint(
                "contract.operationId 必须为 1 到 100 位，只能用英文字母、数字、下划线和连字符。",
            )
            .into());
    }
    if c.contract_schema_version != 1
        || c.operation_version != 0
        || !c.route_binding_digest.is_empty()
    {
        return Err(input_error().with_hint("草稿的 contractSchemaVersion 应为 1，operationVersion 为 0，routeBindingDigest 为空字符串。").into());
    }
    if request.expected_revision >= i64::MAX as u64 {
        return Err(input_error()
            .with_hint("expectedRevision 超出范围。编辑时保留原导出值，新建时填 0。")
            .into());
    }
    if request.classification_confirmed && c.effect.is_none() {
        return Err(input_error().with_hint("classificationConfirmed 为 true 时必须填写 contract.effect，先核对接口的读写分类。").into());
    }
    if request.system_environment_id != system.id
        || format!("{}:{}", c.system_id, c.environment) != system.id
    {
        return Err(scope_error(
            "文件中的 systemEnvironmentId 或 contract 的系统、环境与 --system 不一致，未保存。",
        )
        .into());
    }
    if (request.expected_revision == 0) != is_new {
        return Err(scope_error("文件修订号与新建或编辑方式不符，未保存。")
            .with_hint("新建使用 --new 且 expectedRevision 为 0。编辑使用 --id <编号:环境> 并保留原草稿导出的修订号。").into());
    }
    Ok((request, bytes))
}

pub(super) fn changed_fields(
    previous: Option<&Draft>,
    next: &DraftRequest,
) -> Checked<Vec<String>> {
    let before = serialize(previous.map(|draft| &draft.contract))?;
    let after = serialize(&next.contract)?;
    let mut fields: Vec<_> = after
        .as_object()
        .ok_or_else(input_error)?
        .keys()
        .filter(|key| before.get(key) != after.get(key))
        .cloned()
        .collect();
    if before.get("sse").is_some() && after.get("sse").is_none() {
        fields.push("sse".to_owned());
    }
    if previous.is_none_or(|draft| draft.classification_confirmed != next.classification_confirmed)
    {
        fields.push("classificationConfirmed".to_owned());
    }
    Ok(fields)
}

pub(super) fn export(draft: Draft, output: &str) -> Checked<Value> {
    let request = DraftRequest {
        system_environment_id: draft.system_environment_id,
        expected_revision: draft.revision,
        contract: draft.contract,
        classification_confirmed: draft.classification_confirmed,
    };
    let mut bytes = serde_json::to_vec_pretty(&request).map_err(|_| input_error())?;
    bytes.push(b'\n');
    if bytes.len() as u64 > LIMIT {
        return Err(too_large().into());
    }
    no_credentials(&bytes)?;
    let path = Path::new(output);
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|_| export_error())?;
    file.write_all(&bytes)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|_| export_error())?;
    file.persist_noclobber(path).map_err(|err| {
        if err.error.kind() == std::io::ErrorKind::AlreadyExists {
            Failure::new("DRAFT_FILE_EXISTS", 2, "目标文件已存在，未覆盖。")
                .with_hint("请用 --output <新文件> 指定另一个文件名，保留原文件用于对比。")
        } else {
            export_error()
        }
    })?;
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Export<'a> {
        output: &'a str,
        system_environment_id: String,
        draft_id: String,
        operation_id: String,
        expected_revision: u64,
        hint: &'static str,
    }
    serialize(Export {
        output,
        system_environment_id: request.system_environment_id,
        draft_id: format!("{}:{}", draft.api_id, request.contract.environment),
        operation_id: request.contract.operation_id,
        expected_revision: request.expected_revision,
        hint: "编辑后用 dt-cli manage drafts put --system <系统> --id <编号:环境> --input-file <文件> 预览。请保留原修订号。",
    }).map_err(Into::into)
}
