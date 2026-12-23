//! 只下载服务端统一生成的文档，不从草稿拼装、不调用业务端点。
use super::{
    model::{PlatformProfile, RemoteError},
    session, transport,
};
use crate::{
    Runtime,
    interface::request::Reference,
    output::{Failure, Result},
};
use serde::Serialize;
use std::{
    io::{ErrorKind, Write},
    path::Path,
};

const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Selection<'a> {
    operation_id: &'a str,
    environment: &'a str,
    version: i64,
}

#[derive(Serialize)]
struct Batch<'a> {
    items: Vec<Selection<'a>>,
}

fn too_large() -> Failure {
    Failure::new(
        "REFERENCE_TOO_LARGE",
        2,
        "引用说明超过 16 MiB，未生成文件；请分批下载。",
    )
}

fn exists() -> Failure {
    Failure::new(
        "REFERENCE_FILE_EXISTS",
        2,
        "目标已存在，未覆盖。请用 --out 指定新的文件名。",
    )
}

fn unavailable_output() -> Failure {
    Failure::new(
        "REFERENCE_OUTPUT_FAILED",
        6,
        "无法保存引用说明，请检查输出目录是否存在、可写且空间足够。",
    )
}

pub(super) async fn download(
    rt: &Runtime,
    p: &PlatformProfile,
    input: &Reference,
) -> Result<serde_json::Value> {
    let path = Path::new(&input.output);
    match std::fs::symlink_metadata(path) {
        Ok(_) => return Err(exists()),
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        Err(_) => return Err(unavailable_output()),
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    // 临时文件与最终目标必须同目录；在可信响应通过所有检查前，不暴露最终文件。
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|_| unavailable_output())?;
    let credentials = session::access(rt, p).await?;
    let batch = Batch {
        items: input
            .operations
            .iter()
            .map(|(id, version)| Selection {
                operation_id: id,
                environment: &p.environment,
                version: *version,
            })
            .collect(),
    };
    let response = transport::receive_bounded(
        transport::client()?
            .post(format!(
                "{}/platform/cli/catalog/reference-markdown",
                p.origin
            ))
            .bearer_auth(&credentials.access_token)
            .header(reqwest::header::ACCEPT, "text/markdown, application/json")
            .json(&batch),
        MAX_BYTES,
        too_large,
    )
    .await?;
    if response.status == 413 {
        return Err(too_large());
    }
    if matches!(response.status, 404 | 405) {
        let code = response
            .json
            .then(|| serde_json::from_slice::<RemoteError>(&response.body).ok())
            .flatten()
            .and_then(|e| e.code);
        if code.as_deref() == Some("REFERENCE_UNAVAILABLE") {
            return Err(Failure::new(
                "REFERENCE_UNAVAILABLE",
                4,
                "所选接口中有版本未发布、不存在或本人不可见。整批未导出。",
            )
            .with_hint("用同一业务账号执行 dt-cli search，核对已发布的接口版本后再试。"));
        }
        return Err(Failure::new(
            "REFERENCE_ENDPOINT_UNAVAILABLE",
            6,
            "当前环境没有可用的文档下载入口；请确认开放平台已升级。",
        ));
    }
    let markdown = response.status == 200 && response.markdown;
    let bytes = transport::response_body(response)?;
    let invalid = || {
        Failure::new(
            "REFERENCE_RESPONSE_INVALID",
            6,
            "未收到完整 UTF-8 Markdown；请核对会话及开放平台版本。",
        )
    };
    let text = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
    if !markdown || text.trim().is_empty() || text.contains('\0') {
        return Err(invalid());
    }
    // 防止异常平台把本次凭证回显到可转发文件；其他内容必须原样，不在客户端拼装或改写。
    if text.contains(credentials.access_token.as_str())
        || text.contains(credentials.refresh_token.as_str())
    {
        return Err(Failure::new(
            "PROTECTED_CREDENTIAL_IN_RESPONSE",
            6,
            "平台返回了不应出现在文档中的认证凭证，未生成文件。",
        ));
    }
    tmp.write_all(&bytes)
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|_| unavailable_output())?;
    tmp.persist_noclobber(path).map_err(|e| {
        if e.error.kind() == ErrorKind::AlreadyExists {
            exists()
        } else {
            unavailable_output()
        }
    })?;
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Receipt<'a> {
        output: &'a str,
        environment: &'a str,
        interfaces: usize,
        bytes: usize,
    }
    super::serialize(Receipt {
        output: &input.output,
        environment: &p.environment,
        interfaces: batch.items.len(),
        bytes: bytes.len(),
    })
}
