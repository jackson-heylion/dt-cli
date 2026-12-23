use clap::{Arg, Command};

fn system() -> Arg {
    Arg::new("system")
        .long("system")
        .help("业务系统编码或 系统:环境；环境必须与当前管理登录一致")
}

fn draft_id() -> Arg {
    Arg::new("id")
        .long("id")
        .help("工作区返回的草稿编号，如 42:stg")
}

fn confirm() -> Arg {
    Arg::new("confirm")
        .long("confirm")
        .value_name("SHA256")
        .help("默认只预览。本人核对本次变更后，原命令加上预览的 confirmationDigest 才保存")
}

fn lifecycle_commands() -> Vec<Command> {
    [
        ("publish", "预览从当前草稿发布新版本；不自动启用或授权"),
        (
            "enable",
            "预览启用明确选择的内部或外部通道；不变更人员或客户端授权",
        ),
        ("disable", "预览停用明确选择的内部或外部通道"),
        ("offline", "预览紧急下线：关闭两个通道并挂起接口"),
        ("resume", "预览解除挂起；不等于开通通道或授权"),
        (
            "delete",
            "预览软删除登记：两侧停用、保留历史；不能用 resume 撤销删除",
        ),
    ]
    .into_iter()
    .map(|(name, help)| {
        let cmd = Command::new(name)
            .about(help)
            .arg(Arg::new("profile").long("profile"))
            .arg(system().required(true))
            .arg(draft_id().required(true));
        if matches!(name, "enable" | "disable") {
            cmd.arg(
                Arg::new("channel")
                    .long("channel")
                    .required(true)
                    .value_parser(["internal", "external"])
                    .help("只改所选通道：internal 为员工端，external 为系统应用端"),
            )
        } else {
            cmd
        }
    })
    .collect()
}

pub(super) fn command() -> Command {
    let profile_arg = || Arg::new("profile").long("profile");
    Command::new("manage")
        .about(
            "管理用途独立登录。先用 workspace 查看当前环境可维护的系统；接口变更由服务端按所选系统、环境的负责人权限核对",
        )
        .disable_help_flag(true)
        .subcommand(
            Command::new("guide")
                .about("离线接口自助维护手册，无需登录。直接阅读用 dt-cli manage guide --format table"),
        )
        .subcommand(
            Command::new("login")
                .arg(profile_arg().required(true))
                .args(origin_args())
                .arg(super::platform::environment_arg())
                .arg(
                    Arg::new("no-browser")
                        .long("no-browser")
                        .action(clap::ArgAction::SetTrue),
                ),
        )
        .subcommand(Command::new("check").arg(profile_arg()))
        .subcommand(Command::new("logout").arg(profile_arg()))
        .subcommand(
            Command::new("capabilities")
                .arg(profile_arg())
                .about("服务器支持的协议能力，不代表当前操作者在各系统的权限"),
        )
        .subcommand(
            Command::new("workspace")
                .about("我的可维护系统；指定系统查看接口、修订、待办和设置")
                .arg(profile_arg())
                .arg(system())
                .arg(
                    Arg::new("query")
                        .long("query")
                        .requires("system")
                        .help("在所选系统中按名称、路径、标识或别名检索接口"),
                )
                .arg(Arg::new("page").long("page").default_value("1")),
        )
        .subcommand(
            Command::new("settings")
                .about("查看系统设置，或预览并确认未发布系统的超时调整")
                .subcommand(
                    Command::new("show")
                        .about("查看本系统的维护身份、配置摘要和可编辑状态")
                        .arg(profile_arg())
                        .arg(system().required(true)),
                )
                .subcommand(
                    Command::new("update")
                        .about("仅限没有发布记录的系统。修改请求超时，不变更地址、认证或启停")
                        .arg(profile_arg())
                        .arg(system().required(true))
                        .arg(
                            Arg::new("timeout-ms")
                                .long("timeout-ms")
                                .required(true)
                                .help("100 至 120000 毫秒"),
                        )
                        .arg(confirm()),
                ),
        )
        .subcommand(
            Command::new("systems")
                .arg(profile_arg())
                .arg(
                    Arg::new("id")
                        .long("id")
                        .help("系统编码或工作区返回的系统编码:环境"),
                )
                .arg(Arg::new("page").long("page").default_value("1")),
        )
        .subcommand(
            Command::new("drafts")
                .about("查看、新建或编辑草稿；发布、启停、下线、恢复、删除先预览，再用 manage apply 确认")
                .subcommands(lifecycle_commands())
                .args_conflicts_with_subcommands(true)
                .subcommand_negates_reqs(true)
                .arg(profile_arg())
                .arg(system().required_unless_present("id"))
                .arg(draft_id())
                .arg(Arg::new("page").long("page").default_value("1"))
                .subcommand(
                    Command::new("export")
                        .about("导出本系统指定草稿的可编辑 JSON，包含原修订号，不覆盖已有文件")
                        .arg(profile_arg())
                        .arg(system().required(true))
                        .arg(draft_id().required(true))
                        .arg(Arg::new("output").long("output").required(true)),
                )
                .subcommand(
                    Command::new("put")
                        .about("仅保存草稿，不发布或授权。新建必须选 --new；编辑必须指定 --id")
                        .arg(profile_arg())
                        .arg(system().required(true))
                        .arg(
                            draft_id()
                                .conflicts_with("new")
                                .required_unless_present("new"),
                        )
                        .arg(Arg::new("new").long("new").action(clap::ArgAction::SetTrue))
                        .arg(
                            Arg::new("input-file")
                                .long("input-file")
                                .required(true)
                                .help("完整草稿 JSON；编辑时沿用 export 导出的原修订号"),
                        )
                        .arg(confirm()),
                ),
        )
        .subcommand(
            Command::new("versions")
                .arg(profile_arg())
                .arg(draft_id().required(true))
                .arg(Arg::new("page").long("page").default_value("1")),
        )
        .subcommand(
            Command::new("grants")
                .arg(profile_arg())
                .arg(draft_id().required(true))
                .arg(Arg::new("page").long("page").default_value("1")),
        )
        .subcommand(
            Command::new("audit")
                .arg(profile_arg())
                .arg(
                    Arg::new("id")
                        .long("id")
                        .allow_hyphen_values(true)
                        .required(true),
                )
                .arg(Arg::new("page").long("page").default_value("1")),
        )
        .subcommand(
            Command::new("plan")
                .about("按接入清单生成管理计划；单接口维护可直接用 drafts")
                .arg(profile_arg())
                .arg(Arg::new("manifest").long("manifest").required(true)),
        )
        .subcommand(
            Command::new("inspect").arg(profile_arg()).arg(
                Arg::new("id")
                    .long("id")
                    .allow_hyphen_values(true)
                    .required(true),
            ),
        )
        .subcommand(
            Command::new("status").arg(profile_arg()).arg(
                Arg::new("id")
                    .long("id")
                    .allow_hyphen_values(true)
                    .required(true),
            ),
        )
        .subcommand(
            Command::new("apply")
                .about("确认预览后执行；沿用原计划编号与摘要，服务端重新核对权限")
                .arg(profile_arg())
                .arg(
                    Arg::new("id")
                        .long("id")
                        .allow_hyphen_values(true)
                        .required(true),
                )
                .arg(Arg::new("digest").long("digest").required(true))
                .arg(
                    Arg::new("request-id")
                        .long("request-id")
                        .allow_hyphen_values(true),
                )
                .arg(
                    Arg::new("retry")
                        .long("retry")
                        .action(clap::ArgAction::SetTrue),
                ),
        )
}

fn origin_args() -> Vec<Arg> {
    #[cfg(feature = "local-dev")]
    {
        vec![Arg::new("origin").long("origin").hide(true)]
    }
    #[cfg(not(feature = "local-dev"))]
    {
        vec![]
    }
}
