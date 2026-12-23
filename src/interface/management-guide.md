# dt-cli 接口自助维护手册

适用于在开放平台维护自己系统接口的开发者。示例使用测试环境 STG。开始前先检查目标环境的服务端能力，生产环境需单独核对。

**第一次使用，建议先查一个已有接口，导出后只改标题，预览到 `PREVIEW` 就停。** 这样可以练习整个编辑过程，线上配置和平台草稿都不会改变。

| 你想做什么 | 从哪里开始 |
|---|---|
| 登录、查自己能管的系统和接口 | [1. 找到接口](#find) |
| 修改接口标题、参数或响应定义 | [2. 编辑并保存](#edit) |
| 登记一个新接口 | [3. 新建草稿](#create) |
| 发布新版、确认是否生效 | [4. 发布与验收](#publish) |
| 启用、停用、紧急下线、恢复或删除 | [5. 管理调用入口](#access) |
| 查不到系统、保存冲突、执行超时 | [6. 排查问题](#help) |

<a id="find"></a>
## 1. 找到接口

先确认开放平台管理员已把你设为目标系统、目标环境的负责人（`OWNER`）。仅有应用开发者身份或接口调用权限，无法维护该系统。测试和生产分别授权。

### 登录管理账号

在终端逐条运行。这里的 `editor` 是本机登录记录名，可以自己取名。登录时按提示在浏览器完成本人验证。

```sh
dt-cli version
dt-cli manage login --profile editor --environment stg
dt-cli manage check --profile editor
dt-cli manage capabilities --profile editor
dt-cli manage workspace --profile editor --format table
```

- 离线阅读用 `dt-cli manage guide --format table`。保存为 Markdown 用 `dt-cli manage guide --format table > guide.md`，请选用新的文件名，避免覆盖已有文件。
- 在服务端能力中查找 `draft-save`（保存草稿）和 `registry-actions`（发布、启停等）。缺少对应能力时联系平台管理员确认部署版本。
- 在工作区列表中找到自己的系统。下文用 `orders:stg` 举例，请全部替换成工作区返回的实际值。每条命令都显式指定管理账号，无需切换默认账号。

### 查接口编号

```sh
dt-cli manage workspace --profile editor --system orders:stg --query 订单 --format table
```

可以按名称、路径、接口标识或别名搜索。去掉 `--query 订单` 可查看全部接口的第一页，每页 20 条，下一页加 `--page 2`。

假设你找到“查询订单”，记下这几个值。它们不能混用。

| 示例 | 含义 | 在哪里用 |
|---|---|---|
| `orders:stg` | 系统及环境 | `--system` |
| `42:stg` | 接口登记编号，也叫草稿编号 | `drafts --id`、`versions --id` |
| `order-read` | 接口标识 `operationId` | 检索接口、核对契约 |
| `planId` | 每次动作预览返回的计划编号 | `apply`、`inspect`、`status`、`audit` 的 `--id` |

查详情和历史版本，确认请求方法、路径及当前发布版本与预期一致。

```sh
dt-cli manage drafts --profile editor --system orders:stg --id 42:stg
dt-cli manage versions --profile editor --id 42:stg
```

<a id="edit"></a>
## 2. 编辑并保存

### 导出可编辑文件

```sh
dt-cli manage drafts export --profile editor --system orders:stg --id 42:stg --output edit.json
```

用编辑器打开当前目录下的 `edit.json`。例如，接口实际按订单号查询，可以把 `contract.title` 从“查询订单”改成“按订单号查询订单”。保留其他字段，尤其是 `systemEnvironmentId`、`contract.operationId` 和原修订号 `expectedRevision`。文件已存在时请换一个输出文件名。

### 预览变更

```sh
dt-cli manage drafts put --profile editor --system orders:stg --id 42:stg --input-file edit.json
```

查看返回的 `data.state`。如果是 `UNCHANGED`，文件没有变化，无需保存。如果是 `PREVIEW`，核对系统、接口和变更字段。练习到这里即可。

### 确认保存

确实要保存时，把下面引号内的文字换成刚才返回的 `data.confirmationDigest`。预览后如果又改了文件，请重新预览。

```sh
dt-cli manage drafts put --profile editor --system orders:stg --id 42:stg --input-file edit.json --confirm '本次confirmationDigest'
```

看到 `SAVED`，再查一次详情核对标题、修订号和 `issues`。**此时仅更新了草稿，已发布版本仍保持原样。** 需要发布时跳到[第 4 节](#publish)。

<a id="create"></a>
## 3. 新建草稿

先用工作区按路径和接口标识搜索，避免重复登记。准备好原业务接口的 OpenAPI 文档和成功响应样例。这里登记的是已有业务接口，不会创建后端代码。

将下面的结构示例保存为 UTF-8 文件 `new.json`，最大 3 MiB。示例假设接口无入参、无分页、仅按 HTTP 200 判断成功。请按真实接口填写，勿直接发布示例。

```json
{
  "systemEnvironmentId": "orders:stg",
  "expectedRevision": 0,
  "classificationConfirmed": false,
  "contract": {
    "contractSchemaVersion": 1, "operationId": "order-read", "operationVersion": 0,
    "minimumCliVersion": "0.8.0", "systemId": "orders", "environment": "stg",
    "title": "查询订单", "method": "GET", "path": "/orders", "effect": "READ",
    "media": "NONE", "parameters": [], "requestBodyRequired": false,
    "requestSchema": null, "responseSchema": "{\"type\":\"object\"}",
    "success": {"statusCodes": [200], "bodyPointer": null, "expectedJson": null},
    "pagination": {"kind": "NONE", "placement": "QUERY", "firstPage": 1, "pageSize": 20},
    "viewTypes": [], "dataScope": "self", "sensitiveFields": [], "routeBindingDigest": "",
    "limits": {"maxPages": 1, "maxRecords": 20, "maxBytes": 2097152, "maxSeconds": 30}
  }
}
```

填写时重点检查以下内容。

- **归属和标识**。系统、环境与命令保持一致。新建时 `expectedRevision` 和 `operationVersion` 都填 0。`operationId` 用 1–100 个英文字母、数字、下划线或连字符。
- **读写性质**。按业务效果填写 `effect`。例如用 POST 查询列表也可能是 `READ`。核实后再把 `classificationConfirmed` 改为 `true`。
- **请求与返回**。按真实参数、请求体和返回结构填写。示例中的 `responseSchema` 是转义后的 JSON 字符串。新登记时递归移除参数、请求与响应 Schema 中的 `enum`，包括嵌套和字符串内的 Schema。保留类型、必填项和业务成功条件，允许值写入说明，由业务系统校验。保留原始 OpenAPI。
- **成功条件和权限**。如果 HTTP 200 也可能返回业务失败，按真实成功字段配置 `success`。核对数据范围、分页和限额。不要写入密码、令牌或认证头。

新建使用 `--new`，不传 `--id`。先预览。

```sh
dt-cli manage drafts put --profile editor --system orders:stg --new --input-file new.json
```

核对内容后，替换摘要并确认保存。

```sh
dt-cli manage drafts put --profile editor --system orders:stg --new --input-file new.json --confirm '本次confirmationDigest'
```

保存成功后记下 `data.draft.id`，用它替换后文所有 `42:stg`。如果还需调整，按第 2 节编辑该草稿，避免重复新建。

<a id="publish"></a>
## 4. 发布与验收

### 第一步，预览发布

```sh
dt-cli manage drafts publish --profile editor --system orders:stg --id 42:stg
```

这一步只生成计划。查看返回的 `data`，确认以下三项。

1. `state` 为 `READY`。若为 `NOT_READY`，按 `snapshot.issues` 修正草稿后重新预览。
2. `snapshot.action` 为 `PUBLISH`，系统、接口和 `previousVersion`、`expectedVersion` 符合预期。
3. `before` 和 `after` 中的通道开关保持原状。**已开启的通道会保持开启**，发布前要考虑新版对现有调用方的影响。

### 第二步，确认执行

把引号内的两处文字分别替换为**同一次预览**返回的 `data.planId` 和 `data.digest`。这里不用保存草稿时的 `confirmationDigest`。

```sh
dt-cli manage apply --profile editor --id '本次planId' --digest '本次digest'
```

### 第三步，核对结果

```sh
dt-cli manage status --profile editor --id '本次planId'
dt-cli manage versions --profile editor --id 42:stg
dt-cli manage drafts --profile editor --system orders:stg --id 42:stg
```

- 计划为 `APPLIED`，且版本列表出现预期版本，说明平台已完成发布。
- 首次发布后如需开放调用，按第 5 节开启对应通道。员工或应用还需具备调用授权，可用下方命令查看授权记录。
- 使用有权限的业务账号或应用做一次获准的测试，检查实际返回、业务成功字段和数据范围。写接口请使用明确批准的测试数据。若看到 `businessVerification=NOT_EXECUTED`，说明平台尚未做业务验收。

```sh
dt-cli manage grants --profile editor --id 42:stg
```

<a id="access"></a>
## 5. 管理调用入口

**只选一个符合目的的动作。** 以下各行都是预览命令。每个动作都要单独核对 `snapshot.before` 和 `snapshot.after`，再用该次计划按[第 4 节](#publish)的第二、三步执行和回读。不要复用发布计划。

| 目的 | 预览命令 |
|---|---|
| 允许已授权员工调用 | `dt-cli manage drafts enable --profile editor --system orders:stg --id 42:stg --channel internal` |
| 暂停员工调用，保留应用现状 | `dt-cli manage drafts disable --profile editor --system orders:stg --id 42:stg --channel internal` |
| 允许已授权系统应用调用 | `dt-cli manage drafts enable --profile editor --system orders:stg --id 42:stg --channel external` |
| 暂停应用调用，保留员工现状 | `dt-cli manage drafts disable --profile editor --system orders:stg --id 42:stg --channel external` |
| 紧急下线，关闭两侧并挂起 | `dt-cli manage drafts offline --profile editor --system orders:stg --id 42:stg` |
| 解除挂起 | `dt-cli manage drafts resume --profile editor --system orders:stg --id 42:stg` |
| 软删除登记，关闭两侧并保留历史 | `dt-cli manage drafts delete --profile editor --system orders:stg --id 42:stg` |

**紧急下线后，如何只恢复员工调用？** 先预览并执行 `resume`，回读确认 `suspended=false`。再单独预览并执行 `enable --channel internal`。最后查草稿详情，确认 `internalEnabled=true`、`externalEnabled=false`。启用需要已有发布版本。

**临时停止服务请用停用或下线。** 删除可用于草稿或已发布登记，执行前确认调用方已迁移。删除后无法用 `resume` 恢复。

<a id="help"></a>
## 6. 排查问题

| 现象 | 下一步 |
|---|---|
| 能调用接口，但工作区看不到系统 | 确认使用管理登录，检查环境和分页。请管理员核对该环境的负责人配置。 |
| 没有发布命令，或提示不支持 | 用 `dt-cli manage drafts --help` 检查本机命令，再查服务端能力。升级本机不会升级平台。 |
| 保存时报修订冲突 | 重新导出到新文件，对比并合并自己的改动，再预览。不要手改修订号覆盖他人修改。 |
| 保存草稿超时 | 编辑时按编号查详情，新建时按接口标识搜索，核实是否已保存。 |
| 计划为 `STALE` 或 `EXPIRED` | 查原计划状态和最新接口，确认未生效后重新预览。 |
| 执行超时或返回 `PROCESSING`、`UNKNOWN` | 保留原计划编号，按下方命令查结果。结果未明时不要重新发布。 |
| 发布成功但调用失败 | 检查挂起状态、对应通道、调用方授权和原业务系统权限。保留错误码与 `traceId` 供排查。 |

查原计划的执行结果、预览内容和审计记录时，使用同一个计划编号。

```sh
dt-cli manage status --profile editor --id '原planId'
dt-cli manage inspect --profile editor --id '原planId'
dt-cli manage audit --profile editor --id '原planId'
```
