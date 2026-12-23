# dt-cli

员工使用本人账号登录平台，查找已授权接口并跟踪任务进度。使用说明见[通用 Skill](skills/dt-cli/SKILL.md)。

```sh
dt-cli help
dt-cli login --profile work-stg --environment stg
dt-cli check --profile work-stg
```

示例使用测试环境。新登录默认正式环境。写入结果未知时只核对原记录。任务续办沿用本人、环境和原范围，已读完的多页结果可能来自不同时间点。

## 从源码验证

```sh
cargo build --locked
cargo test --locked --test platform_root_contract
python3 scripts/check_cli_facts.py
```

公开源码由白名单导出，来源和摘要见 `source-export.json`。本地夹具验证只覆盖所运行的场景。发行以公开索引和原生安装结果为准。旧客户端专属资料保持原位，平台既有签名记录继续可读。
