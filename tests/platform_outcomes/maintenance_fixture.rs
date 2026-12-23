//! 仅监听本机并记录每个请求，管理认证与业务认证隔离。没有任何真实系统或数据。
use super::super::{run, setup, writes::request};
use serde_json::{Value, json};
use std::{
    process::Command,
    sync::{Arc, Mutex, MutexGuard},
};
use tokio::io::AsyncWriteExt;

pub(super) fn contract() -> Value {
    json!({
        "contractSchemaVersion":1,"operationId":"order-read","operationVersion":0,
        "minimumCliVersion":"0.8.0","systemId":"orders","environment":"fixture","title":"查询订单",
        "method":"GET","path":"/orders","effect":"READ","media":"NONE","parameters":[],
        "requestSchema":null,"responseSchema":"{}","success":{"statusCodes":[200],"bodyPointer":null,"expectedJson":null},
        "pagination":{"kind":"NONE","pageParameter":null,"sizeParameter":null,"itemsPointer":null,
            "nextPointer":null,"totalPointer":null,"firstPage":1,"pageSize":100,"placement":"QUERY"},
        "viewTypes":[],"dataScope":"self","sensitiveFields":[],"routeBindingDigest":"",
        "limits":{"maxPages":100,"maxRecords":10000,"maxBytes":2097152,"maxSeconds":120},
        "requestBodyRequired":false
    })
}

pub(super) struct State {
    pub system: Value,
    pub draft: Value,
    pub calls: Vec<String>,
    pub writes: Vec<Value>,
    pub deny: Option<(u16, &'static str)>,
    pub write_error: Option<(u16, &'static str)>,
    pub lost_response: bool,
    pub wrong_target: bool,
    pub lifecycle_supported: bool,
    pub lifecycle_blocked: bool,
    pub last_plan: Value,
    pub result: Value,
}

fn failure(status: u16, code: &str) -> (u16, Value) {
    (
        status,
        json!({"code":code,"message":"sensitive-secret","stage":"QUERY","traceId":"trace-management","nextAction":"UNTRUSTED"}),
    )
}

impl State {
    fn new() -> Self {
        Self {
            system: json!({
                "id":"orders:fixture","apiServiceId":7,"configuration":{
                    "systemId":"orders","title":"订单","environment":"fixture","sourceUrl":null,
                    "allowedOrigins":[],"route":{"upstreamBaseUrl":"","authenticationMode":"NONE",
                    "credentialHeader":null,"credentialPrefix":null,"timeoutMillis":2000},
                    "template":null,"enabled":true
                },"lastSyncedAt":null,"lastSyncError":null,"configurationDigest":"a".repeat(64),
                "authority":"MAINTAINER","settingsEditable":true
            }),
            draft: json!({
                "apiId":42,"systemEnvironmentId":"orders:fixture","contract":contract(),"revision":3,
                "changeState":"MANUAL","issues":[],"publishedVersion":0,
                "access":{"internalEnabled":false,"externalEnabled":false,"suspended":false},
                "classificationConfirmed":true,"compatibility":{"revision":3,"executionVersion":1,
                    "evaluatedCliVersion":"0.8.0","requiredCliVersion":"0.8.0","effectiveMinimumCliVersion":"0.8.0",
                    "ready":true,"status":"COMPATIBLE","problems":[],"example":null}
            }),
            calls: vec![],
            writes: vec![],
            deny: None,
            write_error: None,
            lost_response: false,
            wrong_target: false,
            lifecycle_supported: true,
            lifecycle_blocked: false,
            last_plan: Value::Null,
            result: Value::Null,
        }
    }
    fn respond(&mut self, line: &str, payload: Value) -> (u16, Value) {
        self.calls.push(line.to_owned());
        if let Some((status, code)) = self.deny {
            return failure(status, code);
        }
        if line.starts_with("PUT ") {
            self.writes.push(payload.clone());
            if let Some((status, code)) = self.write_error {
                return failure(status, code);
            }
        }
        let mut body = match line.split('?').next().unwrap() {
            "GET /platform/management/capabilities" => {
                json!({"protocolVersion":1,"actorId":"EMPLOYEE:1024","role":"INTERNAL_DEVELOPER","environment":"fixture","operations":if self.lifecycle_supported {vec!["registry-actions"]} else {vec![]},"maximumOperations":100,"planLifetimeSeconds":300})
            }
            "POST /platform/management/drafts/42:fixture/actions/preview" => {
                if payload["systemEnvironmentId"] != "orders:fixture" {
                    return failure(404, "DRAFT_NOT_FOUND");
                }
                if self.system["authority"] != "OWNER" {
                    return failure(403, "AUTH_DENIED");
                }
                let action = payload["action"].as_str().unwrap();
                let mut after = self.draft["access"].clone();
                match action {
                    "PUBLISH" => (),
                    "ENABLE" | "DISABLE" => {
                        after[if payload["channel"] == "INTERNAL" {
                            "internalEnabled"
                        } else {
                            "externalEnabled"
                        }] = json!(action == "ENABLE")
                    }
                    "OFFLINE" | "DELETE" => {
                        after = json!({"internalEnabled":false,"externalEnabled":false,"suspended":true})
                    }
                    "RESUME" => after["suspended"] = json!(false),
                    _ => return failure(422, "INVALID_ARGUMENT"),
                }
                self.last_plan = json!({"protocolVersion":1,"planId":"P".repeat(43),"digest":"f".repeat(64),"actorId":"EMPLOYEE:1024","environment":"fixture","state":if self.lifecycle_blocked{"NOT_READY"}else{"READY"},"expiresAt":9999999999_u64,
                 "snapshot":{"systemEnvironmentId":payload["systemEnvironmentId"],"draftId":if self.wrong_target{"7:fixture"}else{"42:fixture"},"operationId":"order-read","action":action,"channel":payload["channel"],"expectedRevision":3,"expectedAccessRevision":2,"previousVersion":1,"expectedVersion":if action=="PUBLISH"{2}else{1},"before":self.draft["access"],"after":after,"systemDigest":"a".repeat(64),"issues":if self.lifecycle_blocked{vec![json!({"field":"status","message":"not ready"})]}else{vec![]}}});
                self.last_plan.clone()
            }
            path if path == format!("GET /platform/management/plans/{}", "P".repeat(43)) => {
                self.last_plan.clone()
            }
            path if path == format!("POST /platform/management/plans/{}/apply", "P".repeat(43)) => {
                if self.system["authority"] != "OWNER" {
                    return failure(403, "AUTH_DENIED");
                }
                if self.last_plan["state"] != "READY" {
                    return failure(409, "PLAN_NOT_READY");
                }
                if self.last_plan["digest"] != payload["digest"] {
                    return failure(409, "PLAN_DIGEST_MISMATCH");
                }
                self.writes.push(payload.clone());
                self.result = json!({"protocolVersion":1,"planId":self.last_plan["planId"],"digest":payload["digest"],"requestId":payload["requestId"],"state":"APPLIED","published":[],"projection":"COMPLETE","businessVerification":"PENDING","nextAction":"NONE"});
                self.result.clone()
            }
            path if path == format!("GET /platform/management/plans/{}/status", "P".repeat(43)) => {
                self.result.clone()
            }
            "GET /platform/management/systems" => {
                json!({"items":[self.system],"page":1,"pageSize":20,"total":1})
            }
            "GET /platform/management/systems/orders:fixture" => self.system.clone(),
            "GET /platform/management/drafts" => json!({
                "items":[self.draft],"total":1,"page":1,"pageSize":20,
                "attention":{"unpublishedCount":1,"newCount":0,"conflictCount":0,"missingCount":0}
            }),
            "GET /platform/management/drafts/42:fixture" => self.draft.clone(),
            "PUT /platform/management/systems/orders:fixture/settings" => {
                if payload["expectedDigest"] != self.system["configurationDigest"] {
                    return failure(409, "SYSTEM_CONFIGURATION_CHANGED");
                }
                self.system["configurationDigest"] = json!("b".repeat(64));
                self.system["configuration"]["route"]["timeoutMillis"] =
                    payload["timeoutMillis"].clone();
                self.system.clone()
            }
            "PUT /platform/management/drafts" => {
                let new = payload["expectedRevision"] == 0;
                if !new && payload["expectedRevision"] != self.draft["revision"] {
                    return failure(409, "DRAFT_CHANGED");
                }
                self.draft["apiId"] = json!(if new { 43 } else { 42 });
                self.draft["revision"] = json!(payload["expectedRevision"].as_u64().unwrap() + 1);
                self.draft["contract"] = payload["contract"].clone();
                self.draft["classificationConfirmed"] = payload["classificationConfirmed"].clone();
                self.draft.clone()
            }
            _ => return failure(404, "SYSTEM_NOT_FOUND"),
        };
        if line.starts_with("PUT ") && self.wrong_target {
            body["id"] = json!("another:fixture");
            body["systemEnvironmentId"] = json!("another:fixture");
        }
        (200, body)
    }
}

pub(super) struct Fixture {
    pub root: tempfile::TempDir,
    state: Arc<Mutex<State>>,
    server: tokio::task::JoinHandle<()>,
}

impl Fixture {
    pub async fn start() -> Self {
        let root = tempfile::tempdir().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        setup(root.path(), &origin, "MANAGEMENT", "manager", 'M');
        setup(root.path(), &origin, "MANAGEMENT", "alternate", 'Q');
        setup(root.path(), &origin, "CLI", "manager", 'C');
        let state = Arc::new(Mutex::new(State::new()));
        let observed = state.clone();
        let server = tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let (head, payload) = request(&mut socket).await;
                assert!(
                    head.to_lowercase()
                        .contains("authorization: bearer dtp_mgmt_at_")
                );
                assert!(!head.to_lowercase().contains("cookie:"));
                let line = head.lines().next().unwrap().split_once(" HTTP/").unwrap().0;
                let (status, value, lost) = {
                    let mut state = observed.lock().unwrap();
                    let (status, value) = state.respond(line, payload);
                    (
                        status,
                        value,
                        state.lost_response
                            && (line.starts_with("PUT ") || line.ends_with("/apply")),
                    )
                };
                if !lost {
                    let body = value.to_string();
                    socket.write_all(format!("HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
                }
            }
        });
        Self {
            root,
            state,
            server,
        }
    }
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
    pub fn invoke(&self, args: &[&str], code: i32) -> Value {
        let mut cmd = vec!["manage"];
        cmd.extend_from_slice(args);
        if !cmd.contains(&"--profile") {
            cmd.extend(["--profile", "manager"]);
        }
        let (result, exit) = run(self.root.path(), &cmd);
        assert_eq!(exit, code, "{cmd:?}: {result}");
        for secret in ["sensitive-secret", "UNTRUSTED", "dtp_mgmt_", "dtp_cli_"] {
            assert!(!result.to_string().contains(secret));
        }
        result
    }
    pub fn table(&self, args: &[&str]) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_dt-cli"))
            .args(["--format", "table", "manage"])
            .args(args)
            .args(["--profile", "manager"])
            .env("DT_CLI_LOCAL_TEST_CONFIG", self.root.path())
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}
