use clap::{Arg, Command};
pub(super) fn target(command: Command) -> Command {
    command
        .arg(
            Arg::new("operation")
                .long("operation")
                .required_unless_present("alias"),
        )
        .arg(Arg::new("alias").long("alias").conflicts_with("operation"))
        .arg(Arg::new("system").long("system"))
        .arg(Arg::new("version").long("version"))
}
pub(super) fn commands() -> Vec<Command> {
    let profile = || Arg::new("profile").long("profile");
    vec![
        Command::new("search")
            .arg(profile())
            .arg(Arg::new("system").long("system"))
            .arg(Arg::new("name").long("name"))
            .arg(Arg::new("method").long("method"))
            .arg(Arg::new("path").long("path"))
            .arg(Arg::new("page").long("page").default_value("1"))
            .arg(Arg::new("page-size").long("page-size").default_value("20")),
        Command::new("reference")
            .about("下载本人可见的已发布接口引用说明（单个 Markdown 文件），不调用业务。")
            .arg(profile())
            .arg(Arg::new("operation").long("operation").required(true)
                .action(clap::ArgAction::Append).value_name("接口标识@版本")
                .help("从 search 选择 operationId 和 operationVersion；多个接口重复此参数（最多 100 项）。"))
            .arg(Arg::new("out").long("out").visible_alias("output").default_value("api-reference.md")
                .value_name("文件").help("完整 UTF-8 Markdown 输出文件，已存在时不覆盖。")),
        target(Command::new("resolve").arg(profile())),
        target(Command::new("describe").arg(profile())),
        target(Command::new("template").arg(profile()))
            .arg(Arg::new("output").long("output"))
            .arg(
                Arg::new("overwrite-digest")
                    .long("overwrite-digest")
                    .requires("output"),
            ),
    ]
}
