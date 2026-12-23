//! 通过原生二进制与仅监听本机的已授权目录夹具，验证整批原文下载，不访问真实平台。
use super::{run, setup, writes::request};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
};
use tokio::io::AsyncWriteExt;

const ONE: &str = "# 引用说明\r\n\r\n## 门店\n\n示例中的参数保留原样：`编码`。\n";
const TWO: &str = "# 引用说明\r\n\r\n## 门店\n\n## 组织\n\n```json\n{\"rows\":[]}\n```\n";

struct Fixture {
    root: tempfile::TempDir,
    out: tempfile::TempDir,
    calls: Arc<Mutex<Vec<Value>>>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort()
    }
}
impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        setup(root.path(), &origin, "CLI", "person", 'B');
        setup(root.path(), &origin, "MANAGEMENT", "person", 'M');
        let calls = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&calls);
        let task = tokio::spawn(async move {
            loop {
                let (mut sock, _) = listener.accept().await.unwrap();
                let (head, body) = request(&mut sock).await;
                assert!(head.starts_with("POST /platform/cli/catalog/reference-markdown HTTP/"));
                let headers = head.to_ascii_lowercase();
                assert!(headers.contains("authorization: bearer dtp_cli_at_"));
                assert!(headers.contains("content-type: application/json"));
                assert!(!headers.contains("cookie:"));
                captured.lock().unwrap().push(body.clone());
                let items = body["items"].as_array().unwrap();
                assert!(items.iter().all(|i| i["environment"] == "fixture"));
                let marker = items.last().unwrap()["operationId"].as_str().unwrap();
                let forbidden = r#"{"code":"AUTH_DENIED","message":"private-backend-message"}"#;
                let hidden =
                    r#"{"code":"REFERENCE_UNAVAILABLE","message":"private-backend-message"}"#;
                let reflected = format!("# 误返回 dtp_cli_at_{}", "A".repeat(43));
                let (status, media, bytes): (u16, &str, &[u8]) = match marker {
                    "denied" => (403, "application/json", forbidden.as_bytes()),
                    "hidden" => (404, "application/json", hidden.as_bytes()),
                    "legacy" => (404, "text/html", b"private-backend-message"),
                    "login-page" => (200, "text/html", b"<html>please log in</html>"),
                    "empty" => (200, "text/markdown", b"  \n"),
                    "broken" => (200, "text/markdown", b"\xff"),
                    "reflected" => (200, "text/markdown", reflected.as_bytes()),
                    "large" => (
                        413,
                        "application/json",
                        br#"{"code":"REFERENCE_TOO_LARGE"}"#,
                    ),
                    "truncated" => (200, "text/markdown", b"# short"),
                    _ if items.len() == 2 => (200, "text/markdown; charset=UTF-8", TWO.as_bytes()),
                    _ => (200, "text/markdown; charset=UTF-8", ONE.as_bytes()),
                };
                let length = bytes.len() + usize::from(marker == "truncated");
                let h = format!(
                    "HTTP/1.1 {status} Test\r\nContent-Type: {media}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
                );
                sock.write_all(h.as_bytes()).await.unwrap();
                sock.write_all(bytes).await.unwrap();
            }
        });
        Self {
            root,
            out,
            calls,
            task,
        }
    }
    fn invoke(&self, items: &[&str], name: &str) -> (PathBuf, Value, i32) {
        let path = self.out.path().join(name);
        let mut args = vec![
            "reference",
            "--profile",
            "person",
            "--out",
            path.to_str().unwrap(),
        ];
        for item in items {
            args.extend(["--operation", item]);
        }
        let (value, exit) = run(self.root.path(), &args);
        (path, value, exit)
    }
    fn calls(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reference_batch_matches_exact_bytes_order_and_does_not_clobber() {
    let f = Fixture::new().await;
    let (path, value, code) = f.invoke(&["shop-list@1", "shop-org@2", "shop-list@1"], "两条.md");
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["data"]["interfaces"], 2);
    assert_eq!(value["data"]["bytes"], TWO.len());
    assert_eq!(std::fs::read(&path).unwrap(), TWO.as_bytes());
    assert_eq!(
        f.calls.lock().unwrap()[0],
        json!({"items":[
            {"operationId":"shop-list","environment":"fixture","version":1},
            {"operationId":"shop-org","environment":"fixture","version":2}
        ]})
    );
    let (_, error, code) = f.invoke(&["shop-org@2"], "两条.md");
    assert_ne!(code, 0);
    assert_eq!(error["error"]["code"], "REFERENCE_FILE_EXISTS");
    assert_eq!(std::fs::read(path).unwrap(), TWO.as_bytes());
    assert_eq!(f.calls(), 1);
    let output = Command::new(env!("CARGO_BIN_EXE_dt-cli"))
        .current_dir(f.out.path())
        .env("DT_CLI_LOCAL_TEST_CONFIG", f.root.path())
        .args([
            "reference",
            "--profile",
            "person",
            "--operation",
            "shop-list@1",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read(f.out.path().join("api-reference.md")).unwrap(),
        ONE.as_bytes()
    );
    assert_eq!(f.calls(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reference_rejects_invalid_selection_missing_access_and_bad_documents_whole_batch() {
    let f = Fixture::new().await;
    for item in [
        "shop",
        "shop@0",
        "shop@-1",
        "shop@1@2",
        "not valid@1",
        "shop@9223372036854775808",
    ] {
        let (path, result, code) = f.invoke(&[item], "never.md");
        assert_ne!(code, 0, "{item}:{result}");
        assert!(!path.exists());
    }
    let over = vec!["shop-list@1"; 101];
    assert_ne!(f.invoke(&over, "never.md").2, 0);
    assert_eq!(f.calls(), 0);
    for (marker, expected) in [
        ("denied", "AUTH_DENIED"),
        ("hidden", "REFERENCE_UNAVAILABLE"),
        ("legacy", "REFERENCE_ENDPOINT_UNAVAILABLE"),
        ("login-page", "REFERENCE_RESPONSE_INVALID"),
        ("empty", "REFERENCE_RESPONSE_INVALID"),
        ("broken", "REFERENCE_RESPONSE_INVALID"),
        ("large", "REFERENCE_TOO_LARGE"),
        ("reflected", "PROTECTED_CREDENTIAL_IN_RESPONSE"),
        ("truncated", "NETWORK_ERROR"),
    ] {
        let item = format!("{marker}@1");
        let (path, result, code) = f.invoke(&["shop-list@1", &item], "never.md");
        assert_ne!(code, 0, "{result}");
        assert!(!path.exists());
        if marker != "truncated" {
            assert_eq!(result["error"]["code"], expected, "{result}");
        }
        assert!(!result.to_string().contains("private-backend-message"));
        assert!(!result.to_string().contains("dtp_cli_at_"));
        assert_eq!(std::fs::read_dir(f.out.path()).unwrap().count(), 0);
    }
    #[cfg(unix)]
    {
        let target = f.out.path().join("link.md");
        std::os::unix::fs::symlink(Path::new("missing.md"), &target).unwrap();
        assert_eq!(
            f.invoke(&["shop-list@1"], "link.md").1["error"]["code"],
            "REFERENCE_FILE_EXISTS"
        );
        assert!(target.is_symlink() && !f.out.path().join("missing.md").exists());
    }
}
