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

pub(super) fn command() -> Command {
    let profile_arg = || Arg::new("profile").long("profile");
    Command::new("manage")
        .about(
            "管理用途独立登录。先用 workspace 查看当前环境可维护的系统；维护人不具备发布或授权权力",
        )
        .disable_help_flag(true)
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
                .about("查看接口草稿；用 export 导出编辑，用 put 预览或确认保存")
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
                .about("原管理接入计划，非委派维护人的草稿保存入口")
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
                .about("原管理计划应用，须具备相应管理权限")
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
