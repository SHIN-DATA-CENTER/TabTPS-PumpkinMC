//! Host adapter for Pumpkin's 0.3.0 WASI Preview 3 component API.
mod commands;
mod displays;

use crate::{
    config::Config,
    metrics::{History, HostStats, Snapshot},
};
use pumpkin_plugin_api::{
    Context, EventHandler, EventPriority, EventRef, Player, Plugin, PluginMetadata, Server,
    TextComponent as Text,
    events_wit::PlayerLeaveEvent,
    permission::{
        Permission,
        PermissionDefault::{self, Allow, Deny, Op},
        PermissionLevel,
    },
    permissions::{FS_READ_DATA, FS_WRITE_DATA, SYS_INFO_CPU, SYS_INFO_RAM},
    register_plugin, scheduler,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn id(p: &Player) -> u128 {
    let u = p.get_id();
    (u128::from(u.high) << 64) | u128::from(u.low)
}

const USE: &str = "tabtps:use";
const DEFAULT: &str = "tabtps:defaultdisplay";
const TICKINFO: &str = "tabtps:tps";
const PING: &str = "tabtps:ping.self";
const OTHERS: &str = "tabtps:ping.others";
const RELOAD: &str = "tabtps:reload";

struct Runtime {
    ctx: Context,
    dir: PathBuf,
    start: Instant,
    config: Mutex<Arc<Config>>,
    registered: Mutex<BTreeSet<String>>,
    dirty: Mutex<BTreeSet<u128>>,
    departed: Mutex<BTreeSet<u128>>,
    next_poll: Mutex<u64>,
    sessions: Mutex<Option<BTreeMap<u128, displays::Session>>>,
    history: Mutex<History>,
    host: Mutex<Option<(u64, HostStats)>>,
    running: AtomicBool,
}

impl Runtime {
    fn ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
    fn config(&self) -> Arc<Config> {
        Arc::clone(&lock(&self.config))
    }
    fn permission(
        &self,
        node: &str,
        description: &str,
        default: PermissionDefault,
    ) -> Result<(), String> {
        if lock(&self.registered).contains(node) {
            return Ok(());
        }
        self.ctx.register_permission(&Permission {
            node: node.to_string(),
            description: description.to_string(),
            default,
            children: vec![],
        })?;
        lock(&self.registered).insert(node.to_string());
        Ok(())
    }
    fn profiles(&self, cfg: &Config) -> Result<(), String> {
        for p in &cfg.profiles {
            if !p.permission.is_empty() && p.permission != DEFAULT {
                self.permission(&p.permission, "Access to a TabTPS display profile", Deny)?;
            }
        }
        Ok(())
    }
    fn reload(&self) -> Result<(), String> {
        let config = Config::load(&self.dir, false)?;
        self.profiles(&config)?;
        *lock(&self.config) = Arc::new(config);
        *lock(&self.next_poll) = 0;
        Ok(())
    }

    async fn profile(cfg: &Config, player: &Player) -> Option<usize> {
        for (i, p) in cfg.profiles.iter().enumerate() {
            if p.permission.is_empty() || player.has_permission(p.permission.clone()).await {
                return Some(i);
            }
        }
        None
    }
    fn system(&self, server: &Server) -> HostStats {
        let now = self.ms();
        let mut cache = lock(&self.host);
        if let Some((last, data)) = *cache
            && now.saturating_sub(last) < 10_000
        {
            return data;
        }
        // get_sys_info() refreshes the entire host; never invoke it per player.
        let sys = server.get_sys_info();
        let data = HostStats {
            cpus: sys.cpu_count,
            ram_bytes: sys.used_memory.zip(sys.total_memory),
        };
        *cache = Some((now, data));
        data
    }
    fn snapshot(server: &Server, info: &pumpkin_plugin_api::server::ServerTickInfo) -> Snapshot {
        let mut s = Snapshot::new(
            server.get_tps(),
            info.average_tick_time,
            f64::from(info.tick_rate),
            info.is_frozen,
        );
        s.players = server.get_player_count();
        s.max_players = server.get_max_players();
        s
    }
}

struct Disconnected(Arc<Runtime>);
impl EventHandler<PlayerLeaveEvent> for Disconnected {
    async fn handle(&self, _: Server, event: EventRef<'_, PlayerLeaveEvent>) {
        if let Ok(e) = event.get() {
            let key = id(&e.player);
            if let Some(sessions) = lock(&self.0.sessions).as_mut() {
                sessions.remove(&key);
            } else {
                // A frame is awaiting the host while it owns the map. Discard the
                // stale connection's bar even if this UUID reconnects immediately.
                lock(&self.0.departed).insert(key);
            }
            *lock(&self.0.next_poll) = 0;
        }
    }
}
#[derive(Default)]
struct TabTps(Mutex<Option<(Arc<Runtime>, u32)>>);
impl Plugin for TabTps {
    fn new() -> Self {
        Self::default()
    }
    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "tabtps".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            authors: vec!["TabTPS contributors".into()],
            description: "TPS, MSPT and ping in the player list, boss bar and action bar".into(),
            dependencies: vec![],
            permissions: [FS_READ_DATA, FS_WRITE_DATA, SYS_INFO_CPU, SYS_INFO_RAM]
                .map(String::from)
                .into(),
        }
    }
    async fn on_load(&self, ctx: Context) -> Result<(), String> {
        let dir = PathBuf::from(ctx.get_data_folder());
        let cfg = Config::load(&dir, true)?;
        let rt = Arc::new(Runtime {
            ctx,
            dir,
            start: Instant::now(),
            config: Mutex::new(Arc::new(cfg)),
            registered: Mutex::default(),
            dirty: Mutex::default(),
            departed: Mutex::default(),
            next_poll: Mutex::default(),
            sessions: Mutex::new(Some(BTreeMap::new())),
            history: Mutex::default(),
            host: Mutex::new(None),
            running: AtomicBool::new(true),
        });
        for (node, description, default) in [
            (USE, "Use TabTPS commands", Allow),
            (DEFAULT, "Use the default TabTPS display profile", Allow),
            (
                TICKINFO,
                "View tick timing and system statistics",
                Op(PermissionLevel::Two),
            ),
            (PING, "View your own latency", Allow),
            (
                OTHERS,
                "View other players' latencies",
                Op(PermissionLevel::Two),
            ),
            (
                RELOAD,
                "Reload TabTPS configuration",
                Op(PermissionLevel::Three),
            ),
        ] {
            rt.permission(node, description, default)?;
        }
        rt.profiles(&rt.config())?;
        commands::register(&rt).await;
        rt.ctx.register_event_handler::<PlayerLeaveEvent, _>(
            Disconnected(rt.clone()),
            EventPriority::Normal,
            false,
        );
        let runner = rt.clone();
        let task = scheduler::schedule_repeating_task(1, 1, move |srv| {
            let rt = runner.clone();
            async move { rt.refresh(srv).await }
        });
        *lock(&self.0) = Some((rt, task));
        Ok(())
    }
    async fn on_unload(&self, ctx: Context) -> Result<(), String> {
        if let Some((rt, task)) = lock(&self.0).take() {
            rt.running.store(false, Ordering::Relaxed);
            scheduler::cancel_task(task);
            if let Some(mut sessions) = lock(&rt.sessions).take() {
                for p in ctx.get_server().get_all_players() {
                    if let Some(mut session) = sessions.remove(&id(&p)) {
                        session.clear(&p);
                    }
                }
            }
        }
        Ok(())
    }
}
register_plugin!(TabTps);
