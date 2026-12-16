use super::{OTHERS, PING, RELOAD, Runtime, Server, TICKINFO, Text, USE, displays::line, id, lock};
use crate::{
    config::{Channel, Module},
    metrics::{WINDOWS, ping_page, tick_times},
    preferences::Preferences,
};
use pumpkin_plugin_api::{
    command::{
        Arg, ArgumentType, Command, CommandError, CommandNode as Node, CommandSender as Sender,
        ConsumedArgs, StringType,
    },
    command_wit::Number,
    commands::CommandHandler,
};
use std::sync::Arc;

#[derive(Clone, Copy)]
enum Sub {
    Help(bool),
    About,
    Reload,
    Toggle(Channel),
    Stats,
    Memory,
    SelfPing,
    TargetPing,
    All(bool),
}
struct Handler(Arc<Runtime>, Sub);
fn command(names: &[&str], description: &str) -> Command {
    Command::new(
        &names.iter().map(|n| n.to_string()).collect::<Vec<_>>(),
        description,
    )
}
pub(super) async fn register(rt: &Arc<Runtime>) {
    let h = |sub| Handler(rt.clone(), sub);
    let mut toggle = Node::literal("toggle");
    for c in Channel::ALL {
        toggle = toggle.then(Node::literal(c.label()).execute(h(Sub::Toggle(c))));
    }
    let root = command(&["tabtps"], "Player performance displays")
        .execute(h(Sub::Help(false)))
        .then(
            Node::literal("help").execute(h(Sub::Help(false))).then(
                Node::argument("query", &ArgumentType::String(StringType::Greedy))
                    .execute(h(Sub::Help(true))),
            ),
        )
        .then(Node::literal("about").execute(h(Sub::About)))
        .then(Node::literal("reload").execute(h(Sub::Reload)))
        .then(Node::literal("tps").execute(h(Sub::Stats)))
        .then(toggle);
    let tick = command(&["tickinfo", "mspt"], "Show TPS and tick times").execute(h(Sub::Stats));
    let mem = command(&["memory", "mem", "ram"], "Show host memory").execute(h(Sub::Memory));
    let ping = command(&["ping"], "Show latency")
        .execute(h(Sub::SelfPing))
        .then(
            Node::argument("player", &ArgumentType::String(StringType::SingleWord))
                .execute(h(Sub::TargetPing)),
        );
    let all = command(&["pingall"], "List player latencies")
        .execute(h(Sub::All(false)))
        .then(
            Node::argument("page", &ArgumentType::Integer((Some(1), Some(999))))
                .execute(h(Sub::All(true))),
        );
    for (cmd, perm) in [
        (root, USE),
        (tick, TICKINFO),
        (mem, TICKINFO),
        (ping, USE),
        (all, OTHERS),
    ] {
        rt.ctx.register_command(cmd, perm.to_string()).await;
    }
}
fn say(s: &Sender, text: &str) {
    s.send_message(Text::text(&format!("[TabTPS] {text}")));
}
fn error(msg: &str) -> CommandError {
    CommandError::CommandFailed(Text::text(&format!("[TabTPS] {msg}")))
}
fn player(s: &Sender) -> Result<pumpkin_plugin_api::Player, CommandError> {
    s.as_player().ok_or_else(|| error("Player only"))
}
impl CommandHandler for Handler {
    async fn handle(
        &self,
        s: Sender,
        server: Server,
        args: ConsumedArgs,
    ) -> Result<i32, CommandError> {
        let rt = &self.0;
        let perm = match self.1 {
            Sub::Reload => RELOAD,
            Sub::Memory | Sub::Stats => TICKINFO,
            Sub::SelfPing => PING,
            Sub::TargetPing | Sub::All(_) => OTHERS,
            _ => USE,
        };
        if !s.has_permission(perm.to_string()).await {
            return Err(CommandError::PermissionDenied);
        }
        match self.1 {
            Sub::Help(filtered) => {
                let query = if filtered {
                    match args.get_value("query") {
                        Arg::Simple(v) | Arg::Msg(v) => {
                            v.trim().trim_start_matches('/').to_ascii_lowercase()
                        }
                        _ => return Err(error("Expected a help topic")),
                    }
                } else {
                    String::new()
                };
                let mut topics = vec![
                    "/tabtps toggle <tab|bossbar|actionbar>",
                    "/tabtps about",
                    "/tabtps help [query]",
                ];
                if s.has_permission(PING.to_string()).await {
                    topics.push("/ping");
                }
                if s.has_permission(OTHERS.to_string()).await {
                    topics.extend(["/ping <player>", "/pingall [page]"]);
                }
                if s.has_permission(TICKINFO.to_string()).await {
                    topics.extend([
                        "/tickinfo",
                        "/mspt",
                        "/tabtps tps",
                        "/memory",
                        "/ram",
                        "/mem",
                    ]);
                }
                if s.has_permission(RELOAD.to_string()).await {
                    topics.push("/tabtps reload");
                }
                topics.retain(|v| v.contains(&query));
                if topics.is_empty() {
                    say(&s, "No matching commands");
                } else {
                    say(&s, &topics.join(" | "));
                }
            }
            Sub::About => say(
                &s,
                concat!(
                    "TabTPS for Pumpkin v",
                    env!("CARGO_PKG_VERSION"),
                    " | Rust port of Jason Penilla's TabTPS (MIT)"
                ),
            ),
            Sub::Reload => {
                if let Err(reason) = rt.reload() {
                    return Err(error(&format!(
                        "Reload rejected; previous settings remain active. {reason}"
                    )));
                }
                say(&s, "Configuration reloaded");
            }
            Sub::Toggle(c) => {
                let p = player(&s)?;
                if c == Channel::Tab && p.as_java().is_none() {
                    return Err(error("TAB requires a Java Edition player"));
                }
                let cfg = rt.config();
                let index = Runtime::profile(&cfg, &p)
                    .await
                    .ok_or(CommandError::PermissionDenied)?;
                if !Arc::ptr_eq(&cfg, &rt.config()) {
                    return Err(error("Configuration changed; retry"));
                }
                let profile = &cfg.profiles[index];
                let key = id(&p);
                let new = Preferences::read(&rt.dir, key)
                    .map_err(|_| error("Cannot read preferences"))?
                    .toggled(c, profile)
                    .ok_or(CommandError::PermissionDenied)?;
                new.write(&rt.dir, key)
                    .map_err(|_| error("Cannot save preferences"))?;
                lock(&rt.dirty).insert(key);
                let state = if new.enabled(c, profile) { "on" } else { "off" };
                s.send_message(
                    Text::text(&format!("[TabTPS] {}: {state}", c.label()))
                        .click_run_command(&format!("/tabtps toggle {}", c.label()))
                        .hover_show_text(Text::text("Toggle")),
                );
            }
            Sub::Stats => {
                let info = server.get_tick_info();
                let snapshot = Runtime::snapshot(&server, &info);
                let cfg = rt.config();
                s.send_message(Text::text("[TabTPS] ").add_child(line(
                    &snapshot,
                    &[Module::Tps, Module::Mspt, Module::Players],
                    "  ",
                    &cfg.themes["default"],
                )));
                let windows = lock(&rt.history).windows();
                let times = WINDOWS
                    .into_iter()
                    .zip(windows)
                    .map(|(seconds, v)| {
                        let label = if seconds < 60 {
                            format!("{seconds}s")
                        } else {
                            format!("{}m", seconds / 60)
                        };
                        format!(
                            "{label}: {}",
                            v.map(|v| format!("{v:.2}"))
                                .unwrap_or_else(|| "warming".into())
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" | ");
                say(&s, &format!("Measured TPS | {times}"));
                if let Some(t) = tick_times(&info.tick_times_nanos) {
                    say(
                        &s,
                        &format!(
                            "MSPT avg/min/max ({}): {:.2}/{:.2}/{:.2}",
                            t.samples, t.mean, t.min, t.max
                        ),
                    );
                }
                if info.is_frozen {
                    say(&s, "Ticks frozen");
                }
                if info.is_sprinting {
                    say(&s, "Tick sprint active");
                }
                let host = rt.system(&server);
                s.send_message(Text::text("[TabTPS] ").add_child(line(
                    &crate::metrics::Snapshot { host, ..snapshot },
                    &[Module::Cpu, Module::Memory],
                    "  ",
                    &cfg.themes["default"],
                )));
            }
            Sub::Memory => {
                let host = rt.system(&server);
                if let Some((used, total)) = host.ram_bytes {
                    say(
                        &s,
                        &format!(
                            "Host RAM: {}/{} MiB (not JVM heap)",
                            used / 1048576,
                            total / 1048576
                        ),
                    );
                } else {
                    say(&s, "Host RAM unavailable (sys.info.ram)");
                }
            }
            Sub::SelfPing | Sub::TargetPing => {
                let p = if matches!(self.1, Sub::SelfPing) {
                    player(&s)?
                } else {
                    let name = match args.get_value("player") {
                        Arg::Simple(v) | Arg::Msg(v) => v,
                        _ => return Err(error("Expected a player name")),
                    };
                    server
                        .get_player_by_name(&name)
                        .ok_or_else(|| error("Player not found"))?
                };
                say(&s, &format!("{}: {}ms", p.get_name(), p.get_ping()));
            }
            Sub::All(has_page) => {
                let index = if has_page {
                    match args.get_value("page") {
                        Arg::Num(Ok(Number::Int32(n))) => n as usize,
                        _ => return Err(error("Expected a page number")),
                    }
                } else {
                    1
                };
                let players = server
                    .get_all_players()
                    .into_iter()
                    .map(|p| (p.get_name(), p.get_ping()))
                    .collect();
                let page = ping_page(players, index).ok_or_else(|| error("Page out of range"))?;
                say(
                    &s,
                    &format!(
                        "Ping {index}/{} | {} online | average {}ms",
                        page.pages, page.total, page.average
                    ),
                );
                for (name, ping) in page.rows {
                    s.send_message(Text::text(&format!("  {name}: {ping}ms")));
                }
            }
        }
        Ok(1)
    }
}
