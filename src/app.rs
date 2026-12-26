use crate::config::model::{AppProfile, ProxyMode};
use crate::core::CoreManager;
use crate::error::AppResult;
use crate::subscription::model::Subscription;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{broadcast, Mutex, RwLock};

/// 应用级配置（端口、内核路径、数据目录等），持久化到 app_config.json。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    /// Web 管理面板端口（默认 9677）。
    #[serde(default = "default_web_port")]
    pub web_port: u16,
    /// Mihomo 核心程序路径。
    #[serde(default = "default_core_binary")]
    pub core_binary: PathBuf,
    /// 数据目录（展示用；运行时实际目录由 default_data_dir 决定）。缺省为空。
    #[serde(default)]
    pub data_dir: PathBuf,
    /// Clash API（控制面板）端口（默认 9999）。
    #[serde(default = "default_clash_api_port")]
    pub clash_api_port: u16,
    /// 代理入站端口（SOCKS5/HTTP 混合入口，供系统/浏览器代理设置填写）。
    /// 与 clash_api_port（控制面板端口）不同；默认 10020。
    #[serde(default = "default_proxy_port")]
    pub proxy_port: u16,
    /// Clash API 密钥；缺省为空（空时由 load_or_init 自动生成随机值）。
    #[serde(default)]
    pub api_secret: String,
    #[serde(default)]
    pub enable_tun: bool,
    /// 启用 Windows 系统代理（指向本机 proxy_port）。默认关闭。
    #[serde(default)]
    pub system_proxy: bool,
    #[serde(default)]
    pub autostart: bool,
    /// 延迟测试：测试 URL（多为可访问的轻量地址，如 gstatic generate_204）。
    #[serde(default = "default_latency_url")]
    pub latency_test_url: String,
    /// 延迟测试：并发数（同时探测的节点数）。
    #[serde(default = "default_latency_concurrency")]
    pub latency_concurrency: usize,
    /// 延迟测试：单次超时（毫秒）。
    #[serde(default = "default_latency_timeout")]
    pub latency_timeout: u64,
    /// TUN 协议栈：`gvisor`（默认，连通性最稳）/ `mixed` / `system`。
    /// mixed 在部分 Windows 环境吞吐更好，但可能出现完全上不了网；可在设置里切换。
    #[serde(default = "default_tun_stack")]
    pub tun_stack: String,
    /// TUN MTU。默认 1500 优先连通；需要冲吞吐时可在设置里改到 9000 等。
    #[serde(default = "default_tun_mtu")]
    pub tun_mtu: u32,
    /// TUN DNS 接管模式：native 优先兼容 Windows，hijack 启用完整 DNS 劫持。
    #[serde(default = "default_tun_dns_mode")]
    pub tun_dns_mode: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        let data_dir = default_data_dir();
        let core_binary = exe_dir().join("mihomo.exe");
        AppConfig {
            web_port: 9677,
            core_binary,
            data_dir: data_dir.clone(),
            clash_api_port: 9999,
            proxy_port: default_proxy_port(),
            api_secret: random_secret(),
            enable_tun: false,
            system_proxy: false,
            autostart: false,
            latency_test_url: default_latency_url(),
            latency_concurrency: default_latency_concurrency(),
            latency_timeout: default_latency_timeout(),
            tun_stack: default_tun_stack(),
            tun_mtu: default_tun_mtu(),
            tun_dns_mode: default_tun_dns_mode(),
        }
    }
}

fn default_proxy_port() -> u16 {
    10020
}

fn default_web_port() -> u16 {
    9677
}

fn default_clash_api_port() -> u16 {
    9999
}

fn default_core_binary() -> PathBuf {
    exe_dir().join("mihomo.exe")
}

fn default_latency_url() -> String {
    "https://www.gstatic.com/generate_204".to_string()
}

fn default_latency_concurrency() -> usize {
    50
}

fn default_latency_timeout() -> u64 {
    5000
}

fn default_tun_stack() -> String {
    // gvisor：Windows 上连通性通常最稳。mixed/system 可在设置里手动尝试提速。
    "gvisor".into()
}

fn default_tun_mtu() -> u32 {
    1500
}

fn default_tun_dns_mode() -> String {
    "native".into()
}

fn random_secret() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:016x}", n % 0xFFFF_FFFF_FFFF_FFFF)
}

/// 运行时状态（内存态，不持久化）。通过 WS 推送给浏览器。
#[derive(Debug, Clone, Default)]
pub struct RuntimeStatus {
    pub running: bool,
    pub mode: ProxyMode,
    pub current_node: Option<String>,
    pub traffic_up: u64,
    pub traffic_down: u64,
    /// 最近一拍上行速率（B/s）；代理停止时为 0。
    pub up_rate: u64,
    /// 最近一拍下行速率（B/s）；代理停止时为 0。
    pub down_rate: u64,
    /// 核心当前的全部连接数，包含直连。
    pub active_connections: usize,
}

/// 通过 WebSocket 广播给所有已连接浏览器的事件。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AppEvent {
    Status {
        running: bool,
        mode: ProxyMode,
        current_node: Option<String>,
    },
    Traffic {
        up: u64,
        down: u64,
        /// B/s；旧客户端可忽略（serde default 0）
        #[serde(default)]
        up_rate: u64,
        #[serde(default)]
        down_rate: u64,
        #[serde(default)]
        active_connections: usize,
    },
    Log {
        level: String,
        /// 日志来源：`core`（核心子进程）/`app`（后端业务）/`sub`（订阅）/`latency`/`config`/`http`/`net`。
        /// 前端按来源染色 / 分组，便于排查问题。
        #[serde(default)]
        source: String,
        message: String,
    },
    Subscription {
        id: String,
        status: String,
        progress: u8,
        message: String,
        /// 更新完成后的节点数（进行中为 None）。
        #[serde(default)]
        node_count: Option<usize>,
        /// 最近一次成功更新的时间（RFC3339；进行中为 None）。
        #[serde(default)]
        last_updated: Option<String>,
        /// 失败后的下次自动重试时间（RFC3339；成功后清空）。
        #[serde(default)]
        next_retry_at: Option<String>,
    },
    /// 节点延迟测试结果（id 为节点 ID，latency 为毫秒，None 表示超时/不可达）。
    Latency {
        id: String,
        latency: Option<u32>,
        message: String,
    },
    /// 后台当前节点连通状态；None 表示停止监测并清除托盘告警。
    SelectedNodeReachability {
        id: String,
        reachable: Option<bool>,
    },
    /// 配置模型整体更新（节点 / 选中节点 / 规则 / 模式）。前端据此实时刷新，无需手动刷新页面。
    Profile {
        profile: AppProfile,
    },
    /// 订阅列表整体更新（增删/批量操作后由后端推送，避免前端缓存与后端不一致）。
    SubscriptionsRefresh {
        subscriptions: Vec<Subscription>,
    },
    /// 系统代理 / TUN 等运行时相关配置变更（托盘勾选与设置页联动）。
    Config {
        system_proxy: bool,
        enable_tun: bool,
    },
}

/// 全局共享状态。所有字段均放在 Arc 内，AppState 本身可 Clone 以塞进 Axum State。
#[derive(Clone)]
pub struct AppState {
    /// 串行提交配置，避免一次失败恢复覆盖另一个已经保存的操作。
    pub mutation: Arc<Mutex<()>>,
    pub config: Arc<RwLock<AppConfig>>,
    pub profile: Arc<RwLock<AppProfile>>,
    pub status: Arc<RwLock<RuntimeStatus>>,
    pub core: Arc<CoreManager>,
    pub event_tx: broadcast::Sender<AppEvent>,
    pub subscriptions: Arc<RwLock<Vec<Subscription>>>,
    pub data_dir: PathBuf,
    /// 正在更新的订阅 ID 集合，防止定时调度与手动触发并发重复更新同一订阅。
    pub updating: Arc<Mutex<HashSet<String>>>,
    /// 正在测速的节点，避免重复点击为同一节点启动多份探测。
    pub latency_in_flight: Arc<std::sync::Mutex<HashSet<String>>>,
}

impl AppState {
    pub fn new(config: AppConfig, profile: AppProfile, data_dir: PathBuf) -> Self {
        let (event_tx, _) = broadcast::channel(256);
        let current_node = profile.selected_node.clone();
        let mode = profile.mode;
        let core = CoreManager::new(
            data_dir.join("mihomo.yaml"),
            event_tx.clone(),
        );
        // 加载已持久化的订阅（阶段 5：重启后台后订阅不丢失）
        let subscriptions = crate::subscription::manager::load_subscriptions(&data_dir)
            .unwrap_or_default();
        AppState {
            mutation: Arc::new(Mutex::new(())),
            config: Arc::new(RwLock::new(config)),
            profile: Arc::new(RwLock::new(profile)),
            status: Arc::new(RwLock::new(RuntimeStatus {
                mode,
                current_node,
                ..Default::default()
            })),
            core: Arc::new(core),
            event_tx,
            subscriptions: Arc::new(RwLock::new(subscriptions)),
            data_dir,
            updating: Arc::new(Mutex::new(HashSet::new())),
            latency_in_flight: Arc::new(std::sync::Mutex::new(HashSet::new())),
        }
    }

    pub async fn apply_config(&self, cfg: AppConfig) -> AppResult<()> {
        let _mutation = self.mutation.lock().await;
        let previous = self.config.read().await.clone();
        let profile = self.visible_profile().await;
        crate::config::mihomo::render(&profile, &cfg)?;
        if cfg.web_port == 0 || cfg.web_port == cfg.proxy_port || cfg.web_port == cfg.clash_api_port {
            return Err(anyhow::anyhow!("Web、代理和控制 API 端口必须非零且互不相同").into());
        }
        let running = self.core.is_running().await;
        let controller_changed = previous.clash_api_port != cfg.clash_api_port
            || previous.api_secret != cfg.api_secret || previous.core_binary != cfg.core_binary;
        let result: AppResult<()> = async {
            if running && controller_changed {
                self.core.restart(&profile, &cfg).await?;
            } else {
                self.core.reload_safe(&profile, &cfg).await?;
            }
            if !running && previous.system_proxy {
                crate::system::sysproxy::disable()?;
            }
            if previous.autostart != cfg.autostart {
                crate::system::autostart::set_autostart(cfg.autostart)?;
            }
            crate::config::manager::save_app_config(&self.data_dir, &cfg)?;
            Ok(())
        }.await;
        if let Err(error) = result {
            let restored = if running && (controller_changed || !self.core.is_running().await) {
                self.core.restart(&profile, &previous).await
            } else {
                self.core.reload_safe(&profile, &previous).await
            };
            crate::config::manager::save_app_config(&self.data_dir, &previous)?;
            if previous.autostart != cfg.autostart {
                crate::system::autostart::set_autostart(previous.autostart)?;
            }
            let actual_running = self.core.is_running().await;
            self.status.write().await.running = actual_running;
            self.emit(AppEvent::Status { running: actual_running, mode: profile.mode, current_node: profile.selected_node.clone() });
            if let Err(restore_error) = restored {
                return Err(anyhow::anyhow!("应用设置失败: {error}；恢复旧配置失败: {restore_error}").into());
            }
            return Err(error);
        }
        *self.config.write().await = cfg.clone();
        if previous.web_port != cfg.web_port {
            self.log("warn", format!("Web 端口变更为 {}，重启程序后生效", cfg.web_port));
        }
        self.emit(AppEvent::Config { system_proxy: cfg.system_proxy, enable_tun: cfg.enable_tun });
        Ok(())
    }

    /// 广播一个事件给所有浏览器。
    pub fn emit(&self, ev: AppEvent) {
        let _ = self.event_tx.send(ev);
    }

    /// 便捷的日志广播：source 默认为 "app"。
    pub fn log(&self, level: &str, message: impl Into<String>) {
        self.log_with("app", level, message);
    }

    /// 带来源的日志广播。来源用于前端染色 / 分组（core / app / sub / latency / config / http / net）。
    /// 同时默认追加到 data/logs/yap-xfish.log，方便事后分析。
    pub fn log_with(&self, source: &str, level: &str, message: impl Into<String>) {
        let message = message.into();
        crate::system::log_file::append(source, level, &message);
        let _ = self.event_tx.send(AppEvent::Log {
            level: level.to_string(),
            source: source.to_string(),
            message,
        });
    }

    /// 广播最新配置模型（节点 / 选中节点 / 规则 / 模式），让前端实时刷新。
    /// 仅推送「启用订阅 + 手动节点」，停用订阅的节点不展示（其数据仍保留在持久化 profile 中）。
    
    pub async fn reset_traffic(&self) {
        let mut st = self.status.write().await;
        st.traffic_up = 0;
        st.traffic_down = 0;
        st.up_rate = 0;
        st.down_rate = 0;
        st.active_connections = 0;
    }
pub async fn broadcast_profile(&self) {
        let p = self.visible_profile().await;
        self.emit(AppEvent::Profile { profile: p });
    }

    /// Resolve the current member of the selected fallback pool, or the
    /// ordinary selected node when no pool is active.
    pub async fn active_node_id(&self, profile: &AppProfile, running: bool) -> Option<String> {
        if running
            && profile.mode != crate::config::model::ProxyMode::Direct
            && profile.selected_pool_id.is_some()
        {
            let cfg = self.config.read().await.clone();
            if let Ok(Some(id)) = self.core.active_pool_node(profile, &cfg).await {
                return Some(id);
            }
        }
        profile.selected_node.clone()
    }

    /// 返回仅含「启用订阅的节点 + 手动节点（无 subscription_id）」的 profile。
    /// 停用订阅的节点被排除出渲染与节点列表，但其数据保留在持久化 profile 中，
    /// 重新启用订阅（或重新更新）即可恢复。若当前选中节点属于停用订阅，则回退到
    /// 第一个可见节点（无可见节点则置空，渲染时落入 direct）。
    pub async fn visible_profile(&self) -> AppProfile {
        let p = self.profile.read().await;
        let subs = self.subscriptions.read().await;
        let enabled: std::collections::HashSet<String> = subs
            .iter()
            .filter(|s| s.enabled)
            .map(|s| s.id.clone())
            .collect();
        let mut vis = p.clone();
        vis.nodes.retain(|n| match &n.subscription_id {
            Some(sid) => enabled.contains(sid),
            None => true,
        });
        for node in &mut vis.nodes {
            if let Some(target) = crate::config::mihomo::detour_target(node, &p.nodes) {
                node.detour = Some(target.id.clone());
            }
        }
        let visible_ids: std::collections::HashSet<String> =
            vis.nodes.iter().map(|node| node.id.clone()).collect();
        for pool in &mut vis.node_pools {
            pool.node_ids.retain(|id| visible_ids.contains(id));
            if !pool.node_ids.iter().any(|id| id == &pool.preferred_node_id) {
                if let Some(first) = pool.node_ids.first() {
                    pool.preferred_node_id = first.clone();
                }
            }
        }
        vis.node_pools.retain(|pool| pool.node_ids.len() >= 2);
        if let Some(pool) = vis
            .selected_pool_id
            .as_deref()
            .and_then(|id| vis.node_pools.iter().find(|pool| pool.id == id))
        {
            vis.selected_node = Some(pool.preferred_node_id.clone());
        } else {
            vis.selected_pool_id = None;
        }
        let valid = vis
            .selected_node
            .as_ref()
            .map(|id| vis.nodes.iter().any(|n| &n.id == id))
            .unwrap_or(false);
        if !valid {
            // 节点集合为空时显式 None；不要从空 nodes 列表里"回退到 first"，
            // 那样会从残留订阅里挑出旧节点，造成"未导入订阅仍连接固定节点"。
            vis.selected_node = if vis.nodes.is_empty() {
                None
            } else {
                vis.nodes.first().map(|n| n.id.clone())
            };
        }
        vis
    }
}

/// 生成进程内唯一 ID（订阅、规则等）。
pub fn gen_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static C: AtomicU64 = AtomicU64::new(0);
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:x}{}", n, C.fetch_add(1, Ordering::Relaxed))
}

/// 默认数据目录（便携）：与 exe 同目录的 `data` 子目录。
/// 所有运行时产生的文件（app_config.json / profile.json / subscriptions.json / config.json / 日志等）
/// 都落在这一目录，删除整个程序文件夹即可清除全部数据。
/// 可用环境变量 `PROXY_RS_DATA_DIR` 覆盖（主要用于隔离冒烟测试），优先级最高。
pub fn default_data_dir() -> PathBuf {
    if let Ok(d) = std::env::var("PROXY_RS_DATA_DIR") {
        return PathBuf::from(d);
    }
    exe_dir().join("data")
}

/// 首次使用便携 data 目录时，若旧版 `%LOCALAPPDATA%\Proxy` 存在且本目录尚未初始化，
/// 则一次性复制（复制、不删除）过来，避免已有订阅/配置丢失。
/// 仅在未用 `PROXY_RS_DATA_DIR` 覆盖、且旧目录确实含 app_config.json 时触发。
pub fn maybe_migrate_legacy(data_dir: &std::path::Path) {
    if std::env::var_os("PROXY_RS_DATA_DIR").is_some() {
        return; // 测试/自定义目录不触发迁移
    }
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let legacy = PathBuf::from(local).join("Proxy");
    if !legacy.join("app_config.json").exists() {
        return; // 旧目录无数据，无需迁移
    }
    if data_dir.join("app_config.json").exists() {
        return; // 已迁移或已有数据，跳过
    }
    if let Err(e) = copy_dir_all(&legacy, data_dir) {
        eprintln!("[proxy] 迁移旧数据失败（已忽略，将使用空配置）: {e}");
    }
}

/// The previous updater only knows how to extract `sing-box.exe` from a full package.
/// The migration package stores the Mihomo binary under that temporary legacy name.
pub fn maybe_migrate_mihomo_core(configured_core: &std::path::Path) {
    let exe_dir = exe_dir();
    let targets = [
        exe_dir.join("mihomo.exe"),
        configured_core.to_path_buf(),
    ];
    let candidates = [
        exe_dir.join("sing-box.exe"),
        configured_core.with_file_name("sing-box.exe"),
    ];
    for target in targets {
        if target.exists() {
            continue;
        }
        for candidate in &candidates {
            if !candidate.exists() {
                continue;
            }
            let mut command = std::process::Command::new(candidate);
            command
                .arg("-v")
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                command.creation_flags(0x0800_0000);
            }
            let Ok(output) = command.output() else { continue };
            let version = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            if output.status.success()
                && version.to_ascii_lowercase().contains("mihomo meta")
                && std::fs::rename(candidate, &target).is_ok()
            {
                println!("[proxy] 已完成 Mihomo 核心迁移");
                break;
            }
        }
    }
}

/// 递归复制目录（用于一次性迁移旧数据）。
fn copy_dir_all(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let dest = dst.join(entry.file_name());
        if path.is_dir() {
            copy_dir_all(&path, &dest)?;
        } else {
            std::fs::copy(&path, &dest)?;
        }
    }
    Ok(())
}

/// 当前 exe 所在目录。自包含分发时使用它来定位同包内的 Mihomo 核心，
/// 使 yap-xfish.exe 与 mihomo.exe 放在同一目录即可直接运行，无需额外配置。
pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

/// 加载或初始化配置与配置模型。
pub fn load_or_init(data_dir: &std::path::Path) -> AppResult<(AppConfig, AppProfile)> {
    let mut config = crate::config::manager::load_app_config(data_dir)?;
    let mut profile = crate::config::manager::load_profile(data_dir)?;

    // 运行时数据目录写回 config，供 render 写核心 log.output 等使用。
    let mut dirty = false;
    if config.data_dir != data_dir {
        config.data_dir = data_dir.to_path_buf();
        dirty = true;
    }
    if config
        .core_binary
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("sing-box.exe"))
    {
        config.core_binary.set_file_name("mihomo.exe");
        dirty = true;
    }
    let dns_mode = config.tun_dns_mode.trim().to_ascii_lowercase();
    if !matches!(dns_mode.as_str(), "native" | "hijack") {
        return Err(anyhow::anyhow!(
            "不支持的 TUN DNS 接管模式: {}（应为 native 或 hijack）",
            config.tun_dns_mode
        )
        .into());
    }
    if config.tun_dns_mode != dns_mode {
        config.tun_dns_mode = dns_mode;
        dirty = true;
    }
    // v0.1.25 曾默认 MTU=9000 + mixed/strict_route，部分环境会完全上不了网。
    // 把遗留的 9000 软降到 1500（连通优先）；用户仍可在设置里手动改回。
    if config.tun_mtu == 9000 {
        config.tun_mtu = 1500;
        dirty = true;
    }
    if dirty {
        let _ = crate::config::manager::save_app_config(data_dir, &config);
    }

    // 修复 v0.1.35 引入的「同一订阅内多个节点 id 重复」问题：当时为了解决
    // 机场「剩余流量：192.89 GB」之类改名导致 id 漂移，把 name 从 stable_node_id
    // 哈希里去掉，结果某些机场订阅里 4 条公告占位节点 (kind, server, port) 全
    // 一样，渲染时核心会因重复代理名拒绝启动。
    // v0.1.35+ 在 update_subscription_inner 里给后续重复身份补 "-1" "-2" 后缀，
    // 但已经写盘的历史 profile 仍带重复 id——这里启动时按同规则扫描+改写一次。
    if dedupe_duplicate_node_ids(&mut profile) {
        let _ = crate::config::manager::save_profile(data_dir, &profile);
    }

    Ok((config, profile))
}

/// 扫描并修复 profile.nodes 里的重复 id：按 `subscription_id` 分组，对组内
/// 重复的 id 按出现顺序补 "-1" "-2" … 后缀；返回是否做了改动。
fn dedupe_duplicate_node_ids(profile: &mut AppProfile) -> bool {
    use std::collections::HashMap;
    let mut changed = false;
    // 按订阅分组（手动节点没 subscription_id 视作一个组，单独去重）
    let groups: HashMap<String, Vec<usize>> = {
        let mut g: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, n) in profile.nodes.iter().enumerate() {
            g.entry(n.subscription_id.clone().unwrap_or_else(|| "__manual__".into()))
                .or_default()
                .push(i);
        }
        g
    };
    for (_, idxs) in groups {
        let mut seen: HashMap<String, u32> = HashMap::new();
        for i in idxs {
            let id = profile.nodes[i].id.clone();
            let counter = seen.entry(id).or_insert(0);
            if *counter > 0 {
                profile.nodes[i].id.push('-');
                profile.nodes[i].id.push_str(&counter.to_string());
                changed = true;
            }
            *counter += 1;
        }
    }
    changed
}
