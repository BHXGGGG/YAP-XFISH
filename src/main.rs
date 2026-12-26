// 发布版（release）以 Windows GUI 子系统编译：双击启动不再弹出黑色控制台窗口。
// debug 构建仍保留控制台，方便开发期排错。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod core;
mod error;
mod latency;
mod profile;
mod rules;
mod server;
mod subscription;
mod system;

use std::sync::{Arc, Mutex};

use anyhow::Result;
use app::AppState;
use tokio::sync::mpsc::unbounded_channel;

#[tokio::main]
async fn main() -> Result<()> {
    // 必须在创建托盘/菜单/窗口之前启用 DPI 感知，否则高分屏下系统会
    // 对原生 HMENU 做位图拉伸，托盘右键菜单中文字体会发糊。
    system::dpi::enable();

    // 单实例：已有实例在运行则直接退出（不抢占端口、不重复后台）。
    if !system::single_instance::ensure_single_instance() {
        eprintln!("[proxy] 已有实例在运行，本进程退出。");
        std::process::exit(0);
    }

    let data_dir = app::default_data_dir();
    std::fs::create_dir_all(&data_dir)?;
    // 首次使用便携 data 目录时，若旧版 %LOCALAPPDATA%\Proxy 存在则一次性复制过来，避免订阅/配置丢失。
    app::maybe_migrate_legacy(&data_dir);

    let (app_config, profile) = app::load_or_init(&data_dir)?;
    app::maybe_migrate_mihomo_core(&app_config.core_binary);
    let state = Arc::new(AppState::new(app_config, profile, data_dir.clone()));

    // 应用与 Mihomo API 日志统一落盘到 data/logs/yap-xfish.log。
    system::log_file::init(&data_dir);
    state.log_with(
        "app",
        "info",
        format!(
            "日志目录: {} （yap-xfish.log）",
            data_dir.join("logs").display()
        ),
    );

    // 侧栏「流量统计」依赖此初始化；未调用则 /api/traffic/daily 永远返回 0。
    core::traffic_history::init_history(&data_dir);

    // 按配置应用开机启动（HKCU Run）。
    system::autostart::apply_autostart(state.config.read().await.autostart);

    // 若启用 TUN 但未以管理员身份运行：弹窗让用户选择提权重启或关闭 TUN。
    if state.config.read().await.enable_tun && !crate::system::admin::is_elevated() {
        let app_config_path = data_dir.join("app_config.json");
        crate::system::admin::prompt_tun_elevate_or_disable(&app_config_path);
        // 弹窗内已处理：
        //  - 用户选提权并成功：当前进程已 exit(0)，不会回到这里；
        //  - 提权失败/取消/选否：enable_tun 已被回滚为 false，函数返回。
        // 此时 TUN 已关闭，强制刷新内存中的配置，避免继续走 TUN 启动路径。
        state.config.write().await.enable_tun = false;
    }

    println!("[proxy] 数据目录: {}", data_dir.display());
    println!(
        "[proxy] 管理面板: http://127.0.0.1:{}",
        state.config.read().await.web_port
    );

    // 启动订阅定时调度（周期 / 自定义 Cron 自动更新）
    subscription::scheduler::start(state.clone());

    // 会话上下行累计：轮询 Mihomo /connections 并 WS 推送。
    core::traffic_poller::start(state.clone());

    // 启动系统托盘（独立线程 + Win32 消息泵）与托盘命令处理循环。
    let thread_id: Arc<Mutex<Option<u32>>> = Arc::new(Mutex::new(None));
    let (cmd_tx, cmd_rx) = unbounded_channel();
    system::tray::start_tray(state.clone(), cmd_tx, thread_id.clone());
    tokio::spawn(system::tray::command_loop(
        state.clone(),
        cmd_rx,
        thread_id.clone(),
    ));

    // 程序启动后默认启动本地代理（Mihomo 核心）。
    // 失败不阻断 WebUI / 托盘：用户仍可在面板里手动重试。
    if let Err(e) = auto_start_local_proxy(&state).await {
        eprintln!("[proxy] 启动时自动启动本地代理失败: {e}");
        state.log_with("core", "error", format!("启动时自动启动本地代理失败: {e}"));
    }
    latency::start_selected_node_monitor(state.clone());

    // 首次启动 / 尚未配置订阅：自动打开管理面板到默认浏览器。
    // 不会重复打开：仅在 `subscriptions.json` 缺失或为空时触发；后续托盘左键 / 菜单项保持原行为。
    if crate::subscription::manager::has_no_subscriptions(&data_dir) {
        spawn_open_webui_when_ready(state.clone());
    }

    // 运行 HTTP 服务（浏览器/托盘关闭不影响后台）。ctrl_c 退出。
    let server_state = state.clone();
    tokio::select! {
        r = server::run(server_state) => {
            let _mutation = state.mutation.lock().await;
            if let Err(e) = r {
                eprintln!("[proxy] 服务错误: {e}");
            }
            if state.config.read().await.system_proxy {
                let _ = crate::system::sysproxy::disable();
            }
            let _ = state.core.stop().await;
        }
        _ = tokio::signal::ctrl_c() => {
            let _mutation = state.mutation.lock().await;
            println!("[proxy] 收到退出信号，停止后台…");
            if state.config.read().await.system_proxy {
                let _ = crate::system::sysproxy::disable();
            }
            if let Err(e) = state.core.stop().await {
                eprintln!("[proxy] 关闭 Mihomo 失败: {e}");
            }
        }
    }
    Ok(())
}

/// 程序启动时默认拉起 Mihomo 本地代理。
/// 逻辑与 `/api/core/start` 对齐：用 visible_profile 渲染配置并更新 RuntimeStatus。
async fn auto_start_local_proxy(state: &Arc<AppState>) -> Result<()> {
    let _mutation = state.mutation.lock().await;
    let p = state.visible_profile().await;
    let cfg = state.config.read().await.clone();
    let node_name = p
        .selected_node
        .as_ref()
        .and_then(|id| p.nodes.iter().find(|n| &n.id == id).map(|n| n.name.clone()));
    state.log_with(
        "core",
        "info",
        format!(
            "启动时自动启动本地代理: 模式={:?} 节点={} 节点数={}",
            p.mode,
            node_name.as_deref().unwrap_or("无"),
            p.nodes.len()
        ),
    );
    state.core.start(&p, &cfg).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    let current_node = state.active_node_id(&p, true).await;
    {
        let mut st = state.status.write().await;
        st.running = true;
        st.mode = p.mode;
        st.current_node = current_node.clone();
    }
    state.reset_traffic().await;
    state.emit(app::AppEvent::Status {
        running: true,
        mode: p.mode,
        current_node,
    });
    state.log_with("core", "info", "本地代理已随程序启动");
    println!("[proxy] 本地代理已启动");
    Ok(())
}

/// 后台等待 WebUI 就绪后用系统默认浏览器打开管理面板。
/// 用于「首次启动 / 尚未配置订阅」的引导场景，最多尝试 5 秒。
fn spawn_open_webui_when_ready(state: Arc<AppState>) {
    tokio::spawn(async move {
        let port = state.config.read().await.web_port;
        let url = format!("http://127.0.0.1:{port}");
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let started = std::time::Instant::now();
        loop {
            if std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(300))
                .is_ok()
            {
                break;
            }
            if started.elapsed() > std::time::Duration::from_secs(5) {
                eprintln!("[proxy] 自动打开管理面板超时（>5s）");
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        }
        // 端口可达后再等 200ms，让 axum 真正完成路由就绪。
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        system::tray::shell_open_url(&url);
    });
}
