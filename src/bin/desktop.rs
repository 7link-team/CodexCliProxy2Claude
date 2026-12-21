#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[path = "../desktop_preferences.rs"]
mod desktop_preferences;
use desktop_preferences::{Language, Preferences, Theme, chinese, tr};

use codex_cli_proxy::{
    Config, load_config,
    metrics::MetricsSnapshot,
    random_key, save_config,
    service::{self, Status},
    updater,
};
use eframe::egui::{self, Color32, RichText};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Icon as MenuIcon, IconMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const ACCENT: Color32 = Color32::from_rgb(91, 227, 138);
const MUTED: Color32 = Color32::from_rgb(154, 163, 154);

fn muted(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        MUTED
    } else {
        Color32::from_rgb(104, 97, 87)
    }
}

fn primary(ui: &egui::Ui) -> (Color32, Color32) {
    if ui.visuals().dark_mode {
        (ACCENT, Color32::from_rgb(6, 20, 11))
    } else {
        (Color32::from_rgb(31, 29, 26), Color32::WHITE)
    }
}

fn glass_frame(dark: bool) -> egui::Frame {
    egui::Frame::new()
        .fill(if dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 16)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 170)
        })
        .stroke(egui::Stroke::new(
            1.0_f32,
            if dark {
                Color32::from_rgba_unmultiplied(255, 255, 255, 27)
            } else {
                Color32::from_rgba_unmultiplied(31, 29, 26, 24)
            },
        ))
        .corner_radius(22)
        .inner_margin(20)
        .shadow(egui::epaint::Shadow {
            offset: [0, 6],
            blur: 22,
            spread: 0,
            color: Color32::from_black_alpha(if dark { 65 } else { 20 }),
        })
}

fn paint_backdrop(ui: &egui::Ui) {
    let rect = ui.max_rect();
    let dark = ui.visuals().dark_mode;
    let base = if dark {
        [10.0, 13.0, 11.0]
    } else {
        [245.0, 241.0, 236.0]
    };
    let glows: &[(f32, f32, f32, [f32; 3], f32)] = if dark {
        &[
            (0.1, -0.06, 0.72, [46.0, 170.0, 95.0], 0.42),
            (1.0, 1.0, 0.65, [214.0, 140.0, 50.0], 0.20),
        ]
    } else {
        &[
            (0.08, 0.04, 0.69, [251.0, 220.0, 200.0], 1.0),
            (0.92, 0.06, 0.58, [244.0, 236.0, 189.0], 1.0),
            (0.85, 0.95, 0.65, [214.0, 236.0, 208.0], 1.0),
            (0.06, 0.92, 0.55, [239.0, 224.0, 238.0], 1.0),
        ]
    };
    let mut mesh = egui::Mesh::default();
    let steps: u32 = 20;
    for y in 0..=steps {
        for x in 0..=steps {
            let u = x as f32 / steps as f32;
            let v = y as f32 / steps as f32;
            let mut rgb = base;
            for &(cx, cy, radius, tint, opacity) in glows {
                let weight = (1.0 - ((u - cx).powi(2) + (v - cy).powi(2)).sqrt() / radius)
                    .clamp(0.0, 1.0)
                    .powi(2)
                    * opacity;
                for i in 0..3 {
                    rgb[i] += (tint[i] - rgb[i]) * weight;
                }
            }
            mesh.colored_vertex(
                egui::pos2(
                    rect.left() + rect.width() * u,
                    rect.top() + rect.height() * v,
                ),
                Color32::from_rgb(rgb[0] as u8, rgb[1] as u8, rgb[2] as u8),
            );
            if x < steps && y < steps {
                let i = y * (steps + 1) + x;
                mesh.add_triangle(i, i + 1, i + steps + 1);
                mesh.add_triangle(i + 1, i + steps + 2, i + steps + 1);
            }
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

fn main() -> anyhow::Result<()> {
    if std::env::args().any(|arg| arg == "--serve") {
        let result = load_config().and_then(codex_cli_proxy::run_service);
        if let Err(err) = &result {
            std::fs::write(
                codex_cli_proxy::data_dir()?.join("service-error.log"),
                format!("{err:#}"),
            )?;
        }
        return result;
    }
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([920.0, 700.0])
            .with_min_inner_size([620.0, 400.0])
            .with_icon(app_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "Codex Proxy",
        native,
        Box::new(|cc| Ok(Box::new(Desktop::new(cc)))),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

fn app_icon() -> egui::IconData {
    egui::IconData {
        rgba: include_bytes!("../../assets/app.rgba").to_vec(),
        width: 32,
        height: 32,
    }
}

fn icon(status: Status, active: bool, count: Option<u64>) -> Icon {
    let color = match (status, active) {
        (Status::Running, true) => [76, 151, 243],
        (Status::Running, false) => [80, 222, 163],
        (Status::Stopped, _) => [241, 184, 85],
        (Status::Missing, _) => [130, 148, 168],
    };
    let mut rgba = app_icon().rgba;
    for pixel in rgba.chunks_exact_mut(4) {
        if pixel == [80, 222, 163, 255] {
            pixel[..3].copy_from_slice(&color);
        }
    }
    if let Some(count) = count {
        let digits = [
            [7, 5, 5, 5, 7],
            [2, 6, 2, 2, 7],
            [7, 1, 7, 4, 7],
            [7, 1, 7, 1, 7],
            [5, 5, 7, 1, 1],
            [7, 4, 7, 1, 7],
            [7, 4, 7, 5, 7],
            [7, 1, 1, 1, 1],
            [7, 5, 7, 5, 7],
            [7, 5, 7, 1, 7],
            [0, 2, 7, 2, 0],
        ];
        for pixel in rgba.chunks_exact_mut(4) {
            if pixel[3] != 0 {
                pixel[..3].copy_from_slice(&color);
            }
        }
        let glyphs: Vec<usize> = if count < 10 {
            vec![count as usize]
        } else {
            vec![9, 10]
        };
        let scale = if glyphs.len() == 1 { 4 } else { 3 };
        let width = (glyphs.len() * 4 - 1) * scale;
        let left = (32 - width) / 2;
        let top = (32 - 5 * scale) / 2;
        for (index, glyph) in glyphs.iter().enumerate() {
            for (row, bits) in digits[*glyph].iter().enumerate() {
                for col in 0..3 {
                    if bits & (1 << (2 - col)) != 0 {
                        for dy in 0..scale {
                            for dx in 0..scale {
                                let x = left + index * 4 * scale + col * scale + dx;
                                let y = top + row * scale + dy;
                                rgba[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4]
                                    .copy_from_slice(&[15, 22, 33, 255]);
                            }
                        }
                    }
                }
            }
        }
    }
    Icon::from_rgba(rgba, 32, 32).unwrap()
}

fn status_dot(status: Option<Status>, busy: bool) -> MenuIcon {
    let [r, g, b] = match (status, busy) {
        (_, true) => [76, 151, 243],
        (Some(Status::Running), false) => [40, 182, 110],
        (Some(Status::Stopped), false) => [230, 157, 45],
        _ => [140, 150, 164],
    };
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let distance = ((x as f32 - 7.5).powi(2) + (y as f32 - 7.5).powi(2)).sqrt();
            let alpha = ((5.5 - distance).clamp(0.0, 1.0) * 255.0) as u8;
            rgba.extend_from_slice(&[r, g, b, alpha]);
        }
    }
    MenuIcon::from_rgba(rgba, 16, 16).unwrap()
}

#[derive(Clone, Debug, PartialEq)]
struct Activity {
    stats: MetricsSnapshot,
    bytes_per_second: u64,
    requests_per_second: f64,
    input_tokens_per_second: u64,
    output_tokens_per_second: u64,
}

impl Activity {
    fn brief(&self) -> String {
        format!(
            "{} {} | {:.2} req/s | {:.1} KiB/s | {} / {} tok/s",
            self.stats.active,
            tr("active", "活动"),
            self.requests_per_second,
            self.bytes_per_second as f64 / 1024.0,
            self.input_tokens_per_second,
            self.output_tokens_per_second
        )
    }
}

fn metric_rate(current: u64, previous: u64, elapsed: Duration) -> f64 {
    if elapsed.is_zero() {
        return 0.0;
    }
    current.saturating_sub(previous) as f64 / elapsed.as_secs_f64()
}

fn watch_activity(ctx: egui::Context) -> mpsc::Receiver<Option<Activity>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        runtime.block_on(async move {
            let Ok(client) = reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_millis(800))
                .read_timeout(Duration::from_secs(5))
                .build()
            else {
                return;
            };
            let mut displayed = None;
            loop {
                let response = match load_config() {
                    Ok(config) => client
                        .get(format!("{}/metrics/stream", config.url()))
                        .header("x-api-key", config.key.unwrap_or_default())
                        .send()
                        .await
                        .ok()
                        .and_then(|response| response.error_for_status().ok()),
                    Err(_) => None,
                };
                if let Some(mut response) = response {
                    let mut buffer = Vec::new();
                    let mut baseline: Option<(Instant, MetricsSnapshot)> = None;
                    let mut rates = [0.0_f64; 4];
                    while let Ok(Some(chunk)) = response.chunk().await {
                        buffer.extend_from_slice(&chunk);
                        while let Some(end) = buffer.iter().position(|byte| *byte == b'\n') {
                            let line: Vec<u8> = buffer.drain(..=end).collect();
                            let Some(data) = line.strip_prefix(b"data:") else {
                                continue;
                            };
                            let Ok(stats) = serde_json::from_slice::<MetricsSnapshot>(data) else {
                                continue;
                            };
                            let now = Instant::now();
                            if let Some((sampled_at, previous)) = &baseline {
                                let elapsed = now.duration_since(*sampled_at);
                                if elapsed >= Duration::from_secs(1) {
                                    rates = [
                                        metric_rate(
                                            stats.input_bytes.saturating_add(stats.output_bytes),
                                            previous.input_bytes.saturating_add(previous.output_bytes),
                                            elapsed,
                                        ),
                                        metric_rate(stats.total, previous.total, elapsed),
                                        metric_rate(stats.input_tokens, previous.input_tokens, elapsed),
                                        metric_rate(stats.output_tokens, previous.output_tokens, elapsed),
                                    ];
                                    baseline = Some((now, stats.clone()));
                                }
                            } else {
                                baseline = Some((now, stats.clone()));
                            }
                            let activity = Activity {
                                bytes_per_second: rates[0].round() as u64,
                                requests_per_second: rates[1],
                                input_tokens_per_second: rates[2].round() as u64,
                                output_tokens_per_second: rates[3].round() as u64,
                                stats,
                            };
                            if displayed.as_ref() != Some(&activity) {
                                displayed = Some(activity.clone());
                                if tx.send(Some(activity)).is_err() {
                                    return;
                                }
                                ctx.request_repaint_of(egui::ViewportId::ROOT);
                            }
                        }
                    }
                }
                if displayed.take().is_some() {
                    if tx.send(None).is_err() {
                        return;
                    }
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        });
    });
    rx
}

struct Tray {
    icon: TrayIcon,
    status: IconMenuItem,
    start: MenuItem,
    stop: MenuItem,
    displayed: Option<(Option<Status>, bool, u64)>,
    activity: Option<Activity>,
    open_item: MenuItem,
    copy_item: MenuItem,
    quit_item: MenuItem,
    settings_item: MenuItem,
    language: bool,
}

impl Tray {
    fn new() -> anyhow::Result<Self> {
        let menu = Menu::new();
        let status = IconMenuItem::with_id(
            "status",
            "Service: Checking...",
            true,
            Some(status_dot(None, false)),
            None,
        );
        let start = MenuItem::with_id("start", "Start service", false, None);
        let stop = MenuItem::with_id("stop", "Stop service", false, None);
        let open_item = MenuItem::with_id(
            "open",
            tr("Open Codex Proxy", "打开 Codex Proxy"),
            true,
            None,
        );
        let copy_item = MenuItem::with_id("copy", tr("Copy endpoint", "复制连接地址"), true, None);
        let quit_item = MenuItem::with_id("quit", tr("Quit desktop", "退出桌面程序"), true, None);
        let settings_item = MenuItem::with_id("settings", tr("Settings", "设置"), true, None);
        menu.append_items(&[
            &open_item,
            &settings_item,
            &PredefinedMenuItem::separator(),
            &status,
            &PredefinedMenuItem::separator(),
            &start,
            &stop,
            &copy_item,
            &PredefinedMenuItem::separator(),
            &quit_item,
        ])?;
        let icon = TrayIconBuilder::new()
            .with_icon(icon(Status::Missing, false, None))
            .with_tooltip("Codex Proxy - Checking service")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;
        Ok(Self {
            icon,
            status,
            start,
            stop,
            displayed: None,
            activity: None,
            open_item,
            copy_item,
            quit_item,
            settings_item,
            language: chinese(),
        })
    }

    fn update(&mut self, status: Option<Status>, busy: bool, activity: Option<Activity>) {
        let activity = activity.filter(|_| status == Some(Status::Running));
        let count = activity.as_ref().map_or(0, |a| a.stats.active);
        let active = count > 0;
        let state = (status, busy, count);
        let language_changed = self.language != chinese();
        if self.displayed == Some(state) && self.activity == activity && !language_changed {
            return;
        }
        let label = match (status, busy, active) {
            (_, true, _) => tr("Working...", "处理中…"),
            (Some(Status::Running), false, true) => tr("Processing requests", "正在处理请求"),
            (Some(Status::Running), false, false) => tr("Running", "运行中"),
            (Some(Status::Stopped), false, _) => tr("Stopped", "已停止"),
            (Some(Status::Missing), false, _) => tr("Not installed", "未安装"),
            (None, false, _) => tr("Checking...", "正在检查…"),
        };
        if self
            .displayed
            .map(|(previous, was_busy, _)| (previous, was_busy))
            != Some((status, busy))
            || language_changed
        {
            self.open_item
                .set_text(tr("Open Codex Proxy", "打开 Codex Proxy"));
            self.settings_item.set_text(tr("Settings", "设置"));
            self.copy_item.set_text(tr("Copy endpoint", "复制连接地址"));
            self.quit_item.set_text(tr("Quit desktop", "退出桌面程序"));
            self.start.set_text(tr("Start service", "启动服务"));
            self.stop.set_text(tr("Stop service", "停止服务"));
            let service_label = match (status, busy) {
                (_, true) => tr("Working...", "处理中…"),
                (Some(Status::Running), false) => tr("Running", "运行中"),
                (Some(Status::Stopped), false) => tr("Stopped", "已停止"),
                (Some(Status::Missing), false) => tr("Not installed", "未安装"),
                (None, false) => tr("Checking...", "正在检查…"),
            };
            self.status
                .set_text(format!("{}: {service_label}", tr("Service", "服务")));
            self.status.set_icon(Some(status_dot(status, busy)));
            self.start
                .set_enabled(!busy && matches!(status, Some(Status::Stopped | Status::Missing)));
            self.stop
                .set_enabled(!busy && status == Some(Status::Running));
        }
        if self
            .displayed
            .map(|(previous, _, was_active)| (previous, was_active))
            != Some((status, count))
        {
            let _ = self.icon.set_icon(Some(icon(
                status.unwrap_or(Status::Missing),
                active,
                (cfg!(windows) && status == Some(Status::Running)).then_some(count),
            )));
        }
        let tip = activity.as_ref().map_or_else(
            || format!("Codex Proxy - {label}"),
            |a| format!("Codex Proxy - {label}\n{}", a.brief()),
        );
        let _ = self
            .icon
            .set_tooltip(Some(tip.chars().take(127).collect::<String>()));
        self.language = chinese();
        #[cfg(not(windows))]
        self.icon.set_title(Some(
            activity
                .as_ref()
                .map_or_else(|| label.to_string(), Activity::brief),
        ));
        self.displayed = Some(state);
        self.activity = activity;
    }
}

fn watch_updates(
    ctx: egui::Context,
    operation: Arc<AtomicBool>,
    settings: Arc<AtomicBool>,
    hidden: Arc<AtomicBool>,
) -> (mpsc::Sender<()>, mpsc::Receiver<(String, bool)>) {
    let (request_tx, request_rx) = mpsc::channel();
    let (status_tx, status_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let notify = |message: String, busy| {
            let _ = status_tx.send((message, busy));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        };
        let mut next_check = Instant::now();
        let mut pending = None;
        let mut manual = false;
        loop {
            match request_rx.recv_timeout(Duration::from_secs(2)) {
                Ok(()) => {
                    manual = true;
                    next_check = Instant::now();
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let auto = Preferences::load().auto_update;
            if !auto && !manual {
                if pending.take().is_some() {
                    notify(
                        tr("Automatic updates disabled", "已关闭自动更新").into(),
                        false,
                    );
                }
                continue;
            }
            if pending.is_none() && Instant::now() >= next_check {
                notify(tr("Checking for updates...", "正在检查更新…").into(), true);
                match updater::check("codex-proxy-desktop").and_then(|update| {
                    update
                        .map(|update| updater::download(&update).map(|file| (update, file)))
                        .transpose()
                }) {
                    Ok(Some((update, file))) => {
                        notify(
                            format!(
                                "{} v{}",
                                tr(
                                    "Update ready; waiting for idle service",
                                    "更新已就绪，等待服务空闲"
                                ),
                                update.version
                            ),
                            true,
                        );
                        pending = Some((update, file));
                    }
                    Ok(None) => {
                        notify(tr("Up to date", "已是最新版本").into(), false);
                        manual = false;
                    }
                    Err(err) => {
                        notify(err.to_string(), false);
                        manual = false;
                        next_check = Instant::now() + Duration::from_secs(300);
                        continue;
                    }
                }
                next_check = Instant::now() + Duration::from_secs(30 * 60);
            }
            if pending.is_none()
                || settings.load(Ordering::Acquire)
                || operation
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
            {
                continue;
            }
            let result = (|| -> anyhow::Result<bool> {
                let running = service::status()? == Status::Running;
                if running && !service::stop_for_update()? {
                    return Ok(false);
                }
                let (_, file) = pending.take().unwrap();
                notify(tr("Installing update...", "正在安装更新…").into(), true);
                let executable = std::env::current_exe()?;
                let install = updater::install(&file);
                if running {
                    if let Err(err) = service::start_after_update() {
                        let _ = std::fs::write(
                            codex_cli_proxy::data_dir()?.join("service-error.log"),
                            format!("{err:#}"),
                        );
                        if install.is_err() {
                            return install.map(|_| false);
                        }
                    }
                }
                install?;
                let mut command = std::process::Command::new(executable);
                if hidden.load(Ordering::Acquire) {
                    command.arg("--start-hidden");
                }
                command.spawn()?;
                Ok(true)
            })();
            operation.store(false, Ordering::Release);
            match result {
                Ok(true) => std::process::exit(0),
                Ok(false) => {}
                Err(err) => {
                    pending = None;
                    manual = false;
                    next_check = Instant::now() + Duration::from_secs(300);
                    notify(err.to_string(), false);
                }
            }
        }
    });
    (request_tx, status_rx)
}

#[cfg(windows)]
fn restore_native_window(window: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, IsWindowVisible, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };
    let hwnd = window as windows_sys::Win32::Foundation::HWND;
    if hwnd.is_null() {
        return;
    }
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        } else if IsWindowVisible(hwnd) == 0 {
            ShowWindow(hwnd, SW_SHOW);
        }
        SetForegroundWindow(hwnd);
    }
}

fn opens_window(event: &TrayIconEvent) -> bool {
    matches!(
        event,
        TrayIconEvent::DoubleClick {
            button: tray_icon::MouseButton::Left,
            ..
        }
    ) || cfg!(target_os = "macos")
        && matches!(
            event,
            TrayIconEvent::Click {
                button: tray_icon::MouseButton::Left,
                button_state: tray_icon::MouseButtonState::Up,
                ..
            }
        )
}

struct Desktop {
    config: Config,
    host: String,
    codex: String,
    model: String,
    status: Status,
    message: String,
    busy: bool,
    refreshing: bool,
    show_key: bool,
    tray_ready: bool,
    quit: bool,
    tray: Option<Tray>,
    status_known: bool,
    preferences: Preferences,
    settings_open: bool,
    update_request: mpsc::Sender<()>,
    update_rx: mpsc::Receiver<(String, bool)>,
    update_checking: bool,
    operation: Arc<AtomicBool>,
    settings_active: Arc<AtomicBool>,
    hidden: Arc<AtomicBool>,
    start_hidden: bool,
    startup_service: bool,
    update_message: String,
    activity: Option<Activity>,
    activity_rx: mpsc::Receiver<Option<Activity>>,
    #[cfg(target_os = "linux")]
    tray_status: Option<mpsc::Sender<(Option<Status>, bool, Option<Activity>)>>,
    tx: mpsc::Sender<anyhow::Result<Status>>,
    rx: mpsc::Receiver<anyhow::Result<Status>>,
    refresh_tx: mpsc::Sender<(Instant, anyhow::Result<Status>)>,
    refresh_rx: mpsc::Receiver<(Instant, anyhow::Result<Status>)>,
    checked: Instant,
    menu_events: mpsc::Receiver<MenuEvent>,
    tray_events_rx: mpsc::Receiver<TrayIconEvent>,
}

impl Desktop {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = &cc.egui_ctx;
        let preferences = Preferences::load();
        desktop_preferences::install_fonts(ctx);
        preferences.apply(ctx);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            ctx.style_mut_of(theme, |style| {
                style.spacing.item_spacing = egui::vec2(10.0, 10.0);
                style.spacing.button_padding = egui::vec2(16.0, 9.0);
                style.spacing.interact_size.y = 36.0;
                let dark = theme == egui::Theme::Dark;
                let visuals = &mut style.visuals;
                let ink = if dark {
                    Color32::from_rgb(236, 238, 234)
                } else {
                    Color32::from_rgb(31, 29, 26)
                };
                let surface = if dark {
                    Color32::from_rgb(20, 25, 21)
                } else {
                    Color32::from_rgb(255, 252, 248)
                };
                let line = if dark {
                    Color32::from_rgb(58, 66, 59)
                } else {
                    Color32::from_rgb(219, 212, 202)
                };
                visuals.override_text_color = Some(ink);
                visuals.window_fill = surface;
                visuals.panel_fill = if dark {
                    Color32::from_rgb(10, 13, 11)
                } else {
                    Color32::from_rgb(245, 241, 236)
                };
                visuals.extreme_bg_color = surface;
                visuals.faint_bg_color = surface;
                visuals.window_corner_radius = 22.into();
                visuals.window_stroke = egui::Stroke::new(1.0_f32, line);
                visuals.selection.bg_fill = if dark {
                    Color32::from_rgb(32, 89, 54)
                } else {
                    Color32::from_rgb(222, 233, 177)
                };
                visuals.selection.stroke = egui::Stroke::new(1.0_f32, ink);
                for widget in [
                    &mut visuals.widgets.inactive,
                    &mut visuals.widgets.hovered,
                    &mut visuals.widgets.active,
                    &mut visuals.widgets.open,
                ] {
                    widget.corner_radius = 18.into();
                    widget.bg_fill = surface;
                    widget.weak_bg_fill = surface;
                    widget.bg_stroke = egui::Stroke::new(1.0_f32, line);
                    widget.fg_stroke = egui::Stroke::new(1.0_f32, ink);
                }
                visuals.widgets.hovered.weak_bg_fill = if dark {
                    Color32::from_rgb(40, 55, 43)
                } else {
                    Color32::from_rgb(240, 235, 222)
                };
                visuals.widgets.active.weak_bg_fill = visuals.selection.bg_fill;
                style
                    .text_styles
                    .insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
            });
        }
        let (tx, rx) = mpsc::channel();
        let operation = Arc::new(AtomicBool::new(false));
        let settings_active = Arc::new(AtomicBool::new(false));
        let start_hidden =
            preferences.silent_start || std::env::args().any(|arg| arg == "--start-hidden");
        let hidden = Arc::new(AtomicBool::new(start_hidden));
        let (update_request, update_rx) = watch_updates(
            ctx.clone(),
            operation.clone(),
            settings_active.clone(),
            hidden.clone(),
        );
        let (refresh_tx, refresh_rx) = mpsc::channel();
        let (config, message) = match load_config() {
            Ok(config) => (config, String::new()),
            Err(err) => (Config::default(), err.to_string()),
        };
        let (menu_tx, menu_events) = mpsc::channel();
        let (tray_tx, tray_events_rx) = mpsc::channel();
        #[cfg(windows)]
        let native_window = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            cc.window_handle()
                .ok()
                .and_then(|handle| match handle.as_raw() {
                    RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
                    _ => None,
                })
        };
        let wake = ctx.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            #[cfg(windows)]
            if matches!(event.id.0.as_str(), "open" | "status" | "settings" | "copy") {
                if let Some(window) = native_window {
                    restore_native_window(window);
                }
            }
            let _ = menu_tx.send(event);
            wake.request_repaint_of(egui::ViewportId::ROOT);
        }));
        // The receiver handles native tray events and menu events below.
        let wake = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            #[cfg(windows)]
            if opens_window(&event) {
                if let Some(window) = native_window {
                    restore_native_window(window);
                }
            }
            let _ = tray_tx.send(event);
            wake.request_repaint_of(egui::ViewportId::ROOT);
        }));
        Self {
            host: config.host.to_string(),
            codex: config.codex.display().to_string(),
            model: config.model.clone().unwrap_or_default(),
            config,
            status: Status::Missing,
            message,
            busy: false,
            refreshing: false,
            show_key: false,
            tray_ready: false,
            quit: false,
            tray: None,
            status_known: false,
            preferences,
            settings_open: false,
            update_request,
            update_rx,
            update_checking: false,
            operation,
            settings_active,
            hidden,
            start_hidden,
            startup_service: preferences.auto_start_service,
            update_message: String::new(),
            activity: None,
            activity_rx: watch_activity(ctx.clone()),
            #[cfg(target_os = "linux")]
            tray_status: None,
            tx,
            rx,
            refresh_tx,
            refresh_rx,
            menu_events,
            tray_events_rx,
            checked: Instant::now() - Duration::from_secs(10),
        }
    }

    fn validated_config(&self) -> anyhow::Result<Config> {
        let mut config = self.config.clone();
        config.host = self.host.parse()?;
        config.codex = self.codex.trim().into();
        config.model = (!self.model.trim().is_empty()).then(|| self.model.trim().to_string());
        anyhow::ensure!(
            config.port > 0,
            "Choose a fixed port for the desktop service"
        );
        config.validate()?;
        Ok(config)
    }

    fn action(&mut self, ctx: &egui::Context, action: &'static str) {
        if self.busy
            || self
                .operation
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return;
        }
        let requested_config = if matches!(action, "install" | "start" | "save") {
            match self.validated_config() {
                Ok(config) => {
                    self.config = config.clone();
                    self.codex = config.codex.display().to_string();
                    Some(config)
                }
                Err(err) => {
                    self.message = err.to_string();
                    self.operation.store(false, Ordering::Release);
                    return;
                }
            }
        } else {
            None
        };
        let tx = self.tx.clone();
        self.busy = true;
        self.sync_tray();
        self.checked = Instant::now();
        self.message = match action {
            "install" => tr("Installing...", "正在安装…"),
            "start" => tr("Starting...", "正在启动…"),
            "stop" => tr("Stopping...", "正在停止…"),
            "uninstall" => tr("Uninstalling...", "正在卸载…"),
            _ => tr("Applying...", "正在应用…"),
        }
        .into();
        let wake = ctx.clone();
        let operation = self.operation.clone();
        std::thread::spawn(move || {
            let result = (|| {
                match action {
                    "install" => {
                        save_config(requested_config.as_ref().unwrap())?;
                        service::install()?;
                    }
                    "start" => {
                        if service::status()? != Status::Running {
                            save_config(requested_config.as_ref().unwrap())?;
                            if service::status()? == Status::Missing {
                                service::install()?;
                            }
                            service::start_after_update()?;
                        }
                    }
                    "stop" => service::stop()?,
                    "uninstall" => service::uninstall()?,
                    "save" => service::apply_config(requested_config.as_ref().unwrap())?,
                    _ => {}
                }
                service::status()
            })();
            operation.store(false, Ordering::Release);
            let _ = tx.send(result);
            wake.request_repaint_of(egui::ViewportId::ROOT);
        });
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        if self.busy || self.refreshing {
            return;
        }
        self.refreshing = true;
        let started = Instant::now();
        let tx = self.refresh_tx.clone();
        let wake = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send((started, service::status()));
            wake.request_repaint_of(egui::ViewportId::ROOT);
        });
    }

    fn apply_status(&mut self, status: Status) {
        self.status = status;
        self.status_known = true;
    }

    fn sync_tray(&mut self) {
        let status = self.status_known.then_some(self.status);
        if let Some(tray) = &mut self.tray {
            tray.update(status, self.busy, self.activity.clone());
        }
        #[cfg(target_os = "linux")]
        if let Some(tx) = &self.tray_status {
            let _ = tx.send((status, self.busy, self.activity.clone()));
        }
    }

    fn open(ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn tray_events(&mut self, ctx: &egui::Context) {
        if !self.tray_ready {
            self.tray_ready = true;
            #[cfg(not(target_os = "linux"))]
            match Tray::new() {
                Ok(tray) => self.tray = Some(tray),
                Err(err) => self.message = format!("Tray: {err}"),
            }
            #[cfg(target_os = "linux")]
            {
                let (tx, rx) = mpsc::channel();
                self.tray_status = Some(tx);
                std::thread::spawn(move || {
                    if gtk::init().is_err() {
                        return;
                    }
                    let Ok(mut tray) = Tray::new() else {
                        return;
                    };
                    gtk::glib::timeout_add_local(Duration::from_millis(300), move || {
                        while let Ok((status, busy, activity)) = rx.try_recv() {
                            tray.update(status, busy, activity);
                        }
                        gtk::glib::ControlFlow::Continue
                    });
                    gtk::main();
                });
            }
        }
        while let Ok(event) = self.menu_events.try_recv() {
            match event.id.0.as_str() {
                "open" | "status" => {
                    self.hidden.store(false, Ordering::Release);
                    Self::open(ctx);
                }
                "settings" => {
                    self.hidden.store(false, Ordering::Release);
                    Self::open(ctx);
                    self.settings_open = true;
                }
                "start" => self.action(ctx, "start"),
                "stop" => self.action(ctx, "stop"),
                "copy" => {
                    self.hidden.store(false, Ordering::Release);
                    Self::open(ctx);
                    ctx.copy_text(self.config.url());
                }
                "quit" => {
                    self.quit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                _ => {}
            }
        }
        while let Ok(event) = self.tray_events_rx.try_recv() {
            if opens_window(&event) {
                self.hidden.store(false, Ordering::Release);
                Self::open(ctx);
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit {
            #[cfg(not(target_os = "linux"))]
            let can_hide = self.tray.is_some();
            #[cfg(target_os = "linux")]
            let can_hide = self.tray_status.as_ref().is_some_and(|tx| {
                tx.send((
                    self.status_known.then_some(self.status),
                    self.busy,
                    self.activity.clone(),
                ))
                .is_ok()
            });
            if can_hide {
                self.hidden.store(true, Ordering::Release);
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }
    }

    fn status_summary(&self) -> (&'static str, Color32) {
        if self.busy {
            return (tr("Working...", "处理中…"), Color32::from_rgb(76, 151, 243));
        }
        if !self.status_known {
            return (tr("Checking...", "正在检查…"), MUTED);
        }
        match self.status {
            Status::Running if self.activity.as_ref().is_some_and(|a| a.stats.active > 0) => {
                (tr("Processing", "处理中"), Color32::from_rgb(76, 151, 243))
            }
            Status::Running => (tr("Running", "运行中"), ACCENT),
            Status::Stopped => (tr("Stopped", "已停止"), Color32::from_rgb(245, 187, 90)),
            Status::Missing => (tr("Not installed", "未安装"), MUTED),
        }
    }

    fn activity_bar(&self, ctx: &egui::Context, status: &str, color: Color32) {
        egui::TopBottomPanel::bottom("activity_panel")
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(if ctx.style().visuals.dark_mode {
                        Color32::from_rgb(20, 25, 21)
                    } else {
                        Color32::from_rgb(255, 252, 248)
                    })
                    .inner_margin(egui::Margin::symmetric(14, 9)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Live activity", "实时活动")).strong());
                    ui.label(RichText::new(format!("\u{25cf} {status}")).color(color));
                });
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    let activity = self
                        .activity
                        .as_ref()
                        .filter(|_| self.status == Status::Running);
                    let value =
                        |f: fn(&Activity) -> String| activity.map(f).unwrap_or_else(|| "--".into());
                    for (label, metric) in [
                        (
                            tr("Active requests", "活动请求"),
                            value(|a| a.stats.active.to_string()),
                        ),
                        (
                            tr("Request rate", "请求速率"),
                            value(|a| format!("{:.2} req/s", a.requests_per_second)),
                        ),
                        (
                            tr("Data rate", "数据速率"),
                            value(|a| format!("{:.1} KiB/s", a.bytes_per_second as f64 / 1024.0)),
                        ),
                        (
                            tr("Input rate", "输入速率"),
                            value(|a| format!("{} tok/s", a.input_tokens_per_second)),
                        ),
                        (
                            tr("Output rate", "输出速率"),
                            value(|a| format!("{} tok/s", a.output_tokens_per_second)),
                        ),
                    ] {
                        ui.vertical(|ui| {
                            ui.set_min_width(90.0);
                            ui.label(RichText::new(label).small().color(muted(ui)));
                            ui.label(RichText::new(metric).size(16.0).strong());
                        });
                    }
                });
                if let Some(activity) = self.activity.as_ref().filter(|_| self.status == Status::Running) {
                    let stats = &activity.stats;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(format!("{}: {}  |  {}: {}  |  {}: {}",
                            tr("Requests", "累计请求"), stats.total,
                            tr("Input tokens", "累计输入 Token"), stats.input_tokens,
                            tr("Output tokens", "累计输出 Token"), stats.output_tokens,
                        )).small().color(muted(ui)));
                    });
                    if stats.active > 0 {
                        ui.label(RichText::new(tr(
                            "Token usage updates when Codex finishes each request.",
                            "Token 用量在每次 Codex 请求完成后更新。",
                        )).small().color(muted(ui)));
                    }
                }
            });
    }

    fn check_updates(&mut self, _ctx: &egui::Context) {
        if !self.update_checking {
            self.update_checking = true;
            let _ = self.update_request.send(());
        }
    }

    fn update_release(&mut self, _ctx: &egui::Context) {
        while let Ok((message, checking)) = self.update_rx.try_recv() {
            self.update_message = message;
            self.update_checking = checking;
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        egui::Window::new(tr("Settings", "设置"))
            .id(egui::Id::new("desktop_settings"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(580.0)
            .max_height((ctx.screen_rect().height() - 70.0).max(220.0))
            .vscroll(true)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                let previous = self.preferences;
                ui.label(RichText::new(tr("Appearance", "外观")).size(19.0).strong());
                ui.horizontal(|ui| {
                    ui.label(tr("Language", "语言"));
                    ui.selectable_value(
                        &mut self.preferences.language,
                        Language::English,
                        "English",
                    );
                    ui.selectable_value(&mut self.preferences.language, Language::Chinese, "中文");
                });
                ui.horizontal(|ui| {
                    ui.label(tr("Theme", "主题"));
                    ui.selectable_value(
                        &mut self.preferences.theme,
                        Theme::Auto,
                        tr("Auto", "跟随系统"),
                    );
                    ui.selectable_value(
                        &mut self.preferences.theme,
                        Theme::Light,
                        tr("Light", "浅色"),
                    );
                    ui.selectable_value(
                        &mut self.preferences.theme,
                        Theme::Dark,
                        tr("Dark", "深色"),
                    );
                });
                if previous.language != self.preferences.language
                    || previous.theme != self.preferences.theme
                {
                    self.preferences.apply(ctx);
                    if let Err(err) = self.preferences.save() {
                        self.message = err.to_string();
                    }
                    self.sync_tray();
                }
                ui.separator();
                ui.label(RichText::new(tr("Startup", "启动设置")).size(19.0).strong());
                ui.checkbox(
                    &mut self.preferences.launch_at_login,
                    tr("Launch at login", "开机登录时启动"),
                );
                ui.checkbox(
                    &mut self.preferences.silent_start,
                    tr("Start silently in tray", "静默启动到托盘"),
                );
                ui.checkbox(
                    &mut self.preferences.auto_start_service,
                    tr(
                        "Start proxy service with application",
                        "应用启动时自动运行服务",
                    ),
                );
                if previous.launch_at_login != self.preferences.launch_at_login {
                    if let Err(err) =
                        service::set_desktop_autostart(self.preferences.launch_at_login)
                    {
                        self.preferences.launch_at_login = previous.launch_at_login;
                        self.message = err.to_string();
                    }
                }
                if previous.launch_at_login != self.preferences.launch_at_login
                    || previous.silent_start != self.preferences.silent_start
                    || previous.auto_start_service != self.preferences.auto_start_service
                {
                    if let Err(err) = self.preferences.save() {
                        self.message = err.to_string();
                    }
                }
                ui.separator();
                ui.label(RichText::new(tr("Updates", "版本更新")).size(19.0).strong());
                ui.checkbox(
                    &mut self.preferences.auto_update,
                    tr("Automatic updates", "自动更新"),
                );
                if previous.auto_update != self.preferences.auto_update {
                    if let Err(err) = self.preferences.save() {
                        self.update_message = err.to_string();
                    }
                    if self.preferences.auto_update {
                        let _ = self.update_request.send(());
                    }
                }
                ui.horizontal(|ui| {
                    ui.label(format!("v{VERSION}"));
                    if ui
                        .add_enabled(
                            !self.update_checking,
                            egui::Button::new(tr("Check for updates", "检查更新")),
                        )
                        .clicked()
                    {
                        self.check_updates(ctx);
                    }
                });
                if !self.update_message.is_empty() {
                    ui.label(&self.update_message);
                }
                ui.separator();
                Self::card(ui, |ui| {
                    ui.label(
                        RichText::new(tr("Configuration", "代理配置"))
                            .size(19.0)
                            .strong(),
                    );
                    egui::Grid::new("config")
                        .num_columns(2)
                        .spacing([18.0, 10.0])
                        .show(ui, |ui| {
                            ui.label(tr("Listen address", "监听地址"));
                            ui.text_edit_singleline(&mut self.host);
                            ui.end_row();
                            ui.label(tr("Port", "端口"));
                            ui.add(egui::DragValue::new(&mut self.config.port).range(1..=65535));
                            ui.end_row();
                            ui.label(tr("Codex executable", "Codex 程序路径"));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.codex)
                                    .desired_width(ui.available_width().clamp(160.0, 340.0)),
                            );
                            ui.end_row();
                            ui.label(tr("Codex model", "Codex 模型"));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.model)
                                    .hint_text(tr("Use Codex default", "使用 Codex 默认模型"))
                                    .desired_width(ui.available_width().clamp(160.0, 340.0)),
                            );
                            ui.end_row();
                            ui.label(tr("Concurrent requests", "并发请求数"));
                            ui.add(
                                egui::DragValue::new(&mut self.config.concurrency).range(1..=64),
                            );
                            ui.end_row();
                            ui.label(tr("Timeout (seconds)", "超时（秒）"));
                            ui.add(egui::DragValue::new(&mut self.config.timeout).range(1..=7200));
                            ui.end_row();
                        });
                    if ui
                        .add_enabled(
                            !self.busy,
                            egui::Button::new(tr("Save & apply", "保存并应用")),
                        )
                        .clicked()
                    {
                        self.action(ctx, "save");
                    }
                    ui.label(
                        RichText::new(tr(
                            "Only changed proxy parameters require a restart. Active requests finish first.",
                            "仅修改代理参数时才会重启，正在处理的请求会先完成。",
                        ))
                        .color(muted(ui))
                        .small(),
                    );
                });
            });
        self.settings_open = open;
        self.settings_active.store(open, Ordering::Release);
    }

    fn card(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
        glass_frame(ui.visuals().dark_mode).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            content(ui);
        });
    }
}

impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.tray_events(ctx);
        if self.startup_service && !self.busy {
            self.startup_service = false;
            self.action(ctx, "start");
        }
        if self.start_hidden {
            self.start_hidden = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        if ctx.input(|i| i.viewport().minimized.unwrap_or(false)) {
            self.hidden.store(true, Ordering::Release);
        } else if ctx.input(|i| i.viewport().focused.unwrap_or(false)) {
            self.hidden.store(false, Ordering::Release);
        }
        self.settings_active
            .store(self.settings_open, Ordering::Release);
        let mut changed = false;
        while let Ok(activity) = self.activity_rx.try_recv() {
            self.activity = activity;
            changed = true;
        }
        if changed {
            self.sync_tray();
        }
        if let Ok(result) = self.rx.try_recv() {
            self.busy = false;
            self.checked = Instant::now();
            match result {
                Ok(status) => {
                    self.apply_status(status);
                    self.message = tr("Done", "完成").into();
                }
                Err(err) => {
                    self.status_known = false;
                    self.message = err.to_string();
                    self.checked = Instant::now() - Duration::from_secs(5);
                }
            }
            self.sync_tray();
        }
        if let Ok((started, result)) = self.refresh_rx.try_recv() {
            self.refreshing = false;
            if !self.busy && started >= self.checked {
                self.checked = Instant::now();
                match result {
                    Ok(status) => self.apply_status(status),
                    Err(err) => {
                        self.status_known = false;
                        self.message = err.to_string();
                    }
                }
                self.sync_tray();
            }
        }
        if !self.busy && !self.refreshing {
            let remaining = Duration::from_secs(5).saturating_sub(self.checked.elapsed());
            if remaining.is_zero() {
                self.refresh(ctx);
            } else {
                ctx.request_repaint_after(remaining);
            }
        }
        self.update_release(ctx);
        let (status, color) = self.status_summary();
        let color = if ctx.style().visuals.dark_mode {
            color
        } else if color == ACCENT {
            Color32::from_rgb(63, 95, 14)
        } else {
            color
        };
        self.activity_bar(ctx, status, color);
        egui::CentralPanel::default().show(ctx, |ui| {
            paint_backdrop(ui);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("\u{25c6}").size(29.0).color(ACCENT));
                    ui.label(RichText::new("Codex Proxy").size(28.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("v{VERSION}")).color(muted(ui)));
                        if ui.button(tr("Settings", "设置")).clicked() { self.settings_open = true; }
                    });
                });
                ui.label(RichText::new(tr("Local Codex  \u{2192}  Claude API", "本地 Codex  \u{2192}  Claude API")).color(muted(ui)));
                ui.add_space(8.0);
                Self::card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tr("SERVICE", "服务")).color(muted(ui)).small());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("\u{25cf}  {status}")).color(color).strong());
                        });
                    });
                    ui.label(RichText::new(self.config.url()).monospace().size(21.0));
                    ui.horizontal_wrapped(|ui| {
                        let (fill, text) = primary(ui);
                        let start = egui::Button::new(RichText::new(tr("Start", "启动")).color(text).strong()).fill(fill).corner_radius(18);
                        if ui.add_enabled(!self.busy && self.status != Status::Running, start).clicked() { self.action(ctx, "start"); }
                        if ui.add_enabled(!self.busy && self.status == Status::Running, egui::Button::new(tr("Stop", "停止"))).clicked() { self.action(ctx, "stop"); }
                        if ui.add_enabled(!self.busy && self.status == Status::Missing, egui::Button::new(tr("Install", "安装"))).clicked() { self.action(ctx, "install"); }
                        if ui.add_enabled(!self.busy && self.status != Status::Missing, egui::Button::new(tr("Uninstall", "卸载"))).clicked() { self.action(ctx, "uninstall"); }
                    });
                });
                Self::card(ui, |ui| {
                    ui.label(RichText::new(tr("Connection", "连接信息")).size(19.0).strong());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr("Endpoint", "连接地址"));
                        if ui.button(tr("Copy", "复制")).clicked() { ctx.copy_text(self.config.url()); }
                        if ui.button(tr("Copy Claude settings", "复制 Claude 配置")).clicked() {
                            ctx.copy_text(serde_json::json!({"env":{"ANTHROPIC_BASE_URL":self.config.url(),"ANTHROPIC_AUTH_TOKEN":self.config.key}}).to_string());
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr("API key", "API 密钥"));
                        ui.add(egui::TextEdit::singleline(self.config.key.get_or_insert_with(random_key)).password(!self.show_key).desired_width(220.0));
                        if ui.button(if self.show_key {tr("Hide", "隐藏")} else {tr("Show", "显示")}).clicked() { self.show_key = !self.show_key; }
                        if ui.button(tr("Random", "随机生成")).clicked() { self.config.key = Some(random_key()); }
                        if ui.button(tr("Copy", "复制")).clicked() { ctx.copy_text(self.config.key.clone().unwrap_or_default()); }
                    });
                });
                if self.busy { ui.spinner(); }
                if !self.message.is_empty() { ui.label(&self.message); }
                if !self.update_message.is_empty() { ui.label(RichText::new(&self.update_message).small().color(muted(ui))); }
                ui.label(RichText::new(tr("Closing this window keeps the service available in the tray.", "关闭窗口后，服务继续在托盘运行。")).color(muted(ui)).small());
            });
        });
        self.settings_window(ctx);
    }
}

#[cfg(test)]
mod activity_tests {
    use super::{Duration, metric_rate};

    #[test]
    fn rates_use_actual_elapsed_time() {
        assert_eq!(metric_rate(300, 100, Duration::from_secs(2)), 100.0);
        assert_eq!(metric_rate(250, 100, Duration::from_millis(1500)), 100.0);
        assert_eq!(metric_rate(200, 100, Duration::from_millis(500)), 200.0);
        assert_eq!(metric_rate(101, 100, Duration::from_secs(4)), 0.25);
    }

    #[test]
    fn idle_and_reset_counters_have_zero_rate() {
        assert_eq!(metric_rate(100, 100, Duration::from_secs(1)), 0.0);
        assert_eq!(metric_rate(10, 100, Duration::from_secs(1)), 0.0);
        assert_eq!(metric_rate(100, 0, Duration::ZERO), 0.0);
    }
}

#[cfg(all(test, windows))]
mod window_tests {
    use super::restore_native_window;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, IsIconic, IsWindowVisible, SW_HIDE, SW_MINIMIZE,
        ShowWindow, WS_OVERLAPPEDWINDOW,
    };

    #[test]
    fn restores_minimized_and_hidden_window() {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let title: Vec<u16> = "Codex Proxy restore test\0".encode_utf16().collect();
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                -10000,
                -10000,
                100,
                100,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!hwnd.is_null());
            ShowWindow(hwnd, SW_MINIMIZE);
            assert_ne!(IsIconic(hwnd), 0);
            restore_native_window(hwnd as isize);
            assert_eq!(IsIconic(hwnd), 0);
            assert_ne!(IsWindowVisible(hwnd), 0);
            ShowWindow(hwnd, SW_HIDE);
            assert_eq!(IsWindowVisible(hwnd), 0);
            restore_native_window(hwnd as isize);
            assert_ne!(IsWindowVisible(hwnd), 0);
            DestroyWindow(hwnd);
        }
    }
}
