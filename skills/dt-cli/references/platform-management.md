# 开放平台接口管理

## 单接口自助维护

管理和业务调用分别登录。复用本人管理记录，缺少时由 Agent 发起登录并保持进程，等本人完成浏览器验证。示例用测试环境，按任务替换账号、系统和编号。

```sh
dt-cli manage login --profile editor --environment stg
dt-cli manage capabilities --profile editor
dt-cli manage workspace --profile editor --format table
dt-cli manage workspace --profile editor --system orders:stg --query 订单
dt-cli manage drafts --profile editor --system orders:stg --id 42:stg
```

按 `--page` 翻页。只维护工作区内本人负责的系统和环境。以下命令省略 `dt-cli manage` 和 `--profile editor`，下列 drafts 命令均带 `--system orders:stg --id 42:stg`，新建用 `--new` 替换 `--id 42:stg`。

- **保存草稿**（需 `draft-save`）。修改先用 `drafts export --output edit.json`，保留标识和原 `expectedRevision`。新建按原接口定义准备完整文件，修订号填 0。用 `drafts put --input-file edit.json` 预览，核对差异并经本人确认后原命令加 `--confirm <confirmationDigest>`。`SAVED` 仅保存草稿。
- **发布和启停**（CLI ≥ 0.8.11 且服务端支持 `registry-actions`）。`drafts publish` 发布新版，保持开关和授权。`drafts enable` 或 `drafts disable` 加 `--channel internal`（员工）或 `--channel external`（系统应用）。
- **下线和删除**。`drafts offline` 关闭两侧并挂起，`drafts resume` 仅解除挂起，需另行启用。`drafts delete` 软删除并保留历史，不能恢复。

发布、启停、下线、恢复和删除均先预览。核对 `READY`、目标、版本和开关变化，本人确认后用本次 `apply --id <planId> --digest <digest>` 执行。结果不明先查 `status --id <planId>`，草稿保存不明则回读接口。执行后核对版本和开关，业务验收另查。不得自动扩大授权。

新登记时保留原始 OpenAPI。发布前递归移除参数、请求和响应 Schema 中的 `enum`（含嵌套和 JSON 字符串，清单接入用 `overrides.adjusted`），保留类型、必填、业务成功条件和 SSE 终态事件。业务系统决定合法取值。遇到仅有枚举的字段，先按具名业务模型确定类型。

## 按 OpenAPI 清单接入

先调用 `manage capabilities`、`systems`、`drafts`；列表按返回页码继续，不能把第一页当作全部接口。已有系统复用完整配置与当前摘要。已有接口核对草稿修订、已发布版本、来源冲突和已有内部授权，保存原状态。

使用当前环境在线 OpenAPI，或有版本证据的原接口定义。仅保留选中路径与递归依赖模型，移除普通参数列表中的认证头声明；认证由路由负责。不能从示例数据猜字段、成功规则或读写性质。Swagger 存在泛型、日期、可空或循环引用问题时，按原具名模型核对并记录调整；不把未解析模型改成任意字典。

将 UTF-8 清单保存到文件，再调用：

```sh
dt-cli manage plan --profile <management-profile> --manifest <manifest.json>
dt-cli manage inspect --profile <management-profile> --id <planId>
```

已有系统的 system 对象完整复用当前配置，不能将其模板、认证模式或路由替换为示例值。结构字段由当前管理协议决定，实际 source.document 放经核对的 OpenAPI 原文；`CONFIGURED` 来源使用当前已登记地址且 document=null。新系统的源站、认证方式、头、超时、允许范围和模板逐项核对。

计划 `NOT_READY` 时根据 `issues` 补齐明确读写分类、成功规则、Schema、视角、数据范围、分页和限额。单个 selection 的 `overrides={adjusted:<完整定义>,fields:[<字段枚举>]}` 只覆盖本次确认字段。

接口业务说明同时记录：精确/包含/语义匹配方式，状态与日期组合，空值/省略含义，字段是否成对生效，业务允许的取值及含义，上游结果ID到下游输入的关系，默认排序及不能支持的排序。类型、必填、范围和已明确的联动尽量由契约校验；用最窄正常/反例核对实际筛选，不把“请求成功”当作条件生效。修正示例文字时同时核对数值约束，避免“最多5条”文字与已发布100条上限矛盾。

分页枚举为 `PAGINATION_KIND`、`PAGINATION_PLACEMENT`、`PAGINATION_PAGE_PARAMETER`、`PAGINATION_SIZE_PARAMETER`、`PAGINATION_ITEMS_POINTER`、`PAGINATION_TOTAL_POINTER`、`PAGINATION_NEXT_POINTER`、`PAGINATION_FIRST_PAGE`、`PAGINATION_PAGE_SIZE`；没有 `PAGINATION` 聚合枚举。正文分页参数使用 `/pageNum` 等 JSON Pointer。

## 应用与验收

核对 READY 计划的本人、环境、所选路径、原修订与摘要、目标版本、路由及授权对象。来源冲突只在实际比较后设置 `acknowledgeSource=true`；它不是通用消错开关。只发布当前任务对应变更，保留其他草稿。

应用前保存 planId、digest 和一个随机 requestId：

```sh
dt-cli manage apply --profile <management-profile> --id <planId> --digest <digest> --request-id <原requestId>
dt-cli manage status --profile <management-profile> --id <planId>
```

超时或丢响应先回读原计划。只有服务端允许恢复原请求时才用原 requestId 和 `--retry`，不能换键盲重试。

APPLIED、授权投影和员工真实调用分别核对。使用员工会话 `resolve` / `describe` 固定版本，验证正常读取与本次相关边界。配置写接口不代表授权发送测试业务数据；用户未给出真实写入指令时验证模板、契约和拒绝边界即可。

较大的来源或计划在代理链路被拒绝时，先缩减到单接口及其依赖模型生成计划。只在输入确有变化后继续，不重复提交相同失败内容。记录具体阻塞与恢复条件，不通过令牌或直连业务接口绕过。
