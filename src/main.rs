#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod hactech;
mod icloud;

use config::AppConfig;
use eframe::egui::{
    self, Align, Color32, ColorImage, FontData, FontDefinitions, FontFamily, FontId, Layout,
    Margin, Rect, RichText, Rounding, Sense, Stroke, TextureHandle, Vec2,
};
use reqwest::blocking::Client;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

const GUIDE_IMAGE_BYTES: &[u8] = include_bytes!("../assets/app_password_guide.jpg");
const APP_ICON_BYTES: &[u8] = include_bytes!("../assets/app_icon_256.png");
const FONT_REGULAR_BYTES: &[u8] = include_bytes!("../assets/GoogleSansFlex-Regular.ttf");
const FONT_BOLD_BYTES: &[u8] = include_bytes!("../assets/GoogleSansFlex-Bold.ttf");
const BRAND_RED: Color32 = Color32::from_rgb(217, 45, 32);
const BRAND_RED_HOVER: Color32 = Color32::from_rgb(185, 28, 28);

#[derive(PartialEq, Eq)]
enum Screen {
    Main,
    Syncing,
}

enum SyncMessage {
    Progress { fraction: f32, log: String },
    Done { ok: usize, fail: usize, ics_path: Option<String> },
    Error(String),
}

struct HactechApp {
    cfg: AppConfig,
    screen: Screen,
    show_guide: bool,
    guide_texture: Option<TextureHandle>,
    validation_error: Option<String>,

    // Sync state
    sync_rx: Option<Receiver<SyncMessage>>,
    progress: f32,
    logs: Vec<String>,
    sync_finished: bool,
    last_ics_path: Option<String>,
}

impl HactechApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_vietnamese_fonts(&cc.egui_ctx);
        let cfg = AppConfig::load();
        Self {
            cfg,
            screen: Screen::Main,
            show_guide: false,
            guide_texture: None,
            validation_error: None,
            sync_rx: None,
            progress: 0.0,
            logs: Vec::new(),
            sync_finished: false,
            last_ics_path: None,
        }
    }

    fn ensure_guide_texture(&mut self, ctx: &egui::Context) -> Option<&TextureHandle> {
        if self.guide_texture.is_none() {
            if let Ok(img) = image::load_from_memory(GUIDE_IMAGE_BYTES) {
                let rgba = img.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let pixels = rgba.as_flat_samples();
                let color_image = ColorImage::from_rgba_unmultiplied(size, pixels.as_slice());
                let tex = ctx.load_texture(
                    "app_password_guide",
                    color_image,
                    egui::TextureOptions::LINEAR,
                );
                self.guide_texture = Some(tex);
            }
        }
        self.guide_texture.as_ref()
    }

    fn apply_theme(&self, ctx: &egui::Context) {
        let mut visuals = if self.cfg.dark_mode {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };

        if self.cfg.dark_mode {
            visuals.panel_fill = Color32::from_rgb(20, 20, 24);
            visuals.window_fill = Color32::from_rgb(26, 26, 30);
            visuals.extreme_bg_color = Color32::from_rgb(34, 34, 40);
            visuals.widgets.inactive.bg_fill = Color32::from_rgb(34, 34, 40);
            visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(82, 82, 91));
            visuals.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, Color32::from_rgb(161, 161, 170));
            visuals.widgets.active.bg_stroke = Stroke::new(1.4_f32, BRAND_RED);
            visuals.override_text_color = Some(Color32::from_rgb(244, 244, 245));
        } else {
            visuals.panel_fill = Color32::WHITE;
            visuals.window_fill = Color32::WHITE;
            visuals.extreme_bg_color = Color32::WHITE;
            visuals.widgets.inactive.bg_fill = Color32::WHITE;
            visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(115, 115, 115));
            visuals.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, Color32::from_rgb(64, 64, 64));
            visuals.widgets.active.bg_stroke = Stroke::new(1.4_f32, BRAND_RED);
            visuals.override_text_color = Some(Color32::from_rgb(17, 17, 17));
        }

        visuals.widgets.inactive.rounding = Rounding::same(8.0);
        visuals.widgets.hovered.rounding = Rounding::same(8.0);
        visuals.widgets.active.rounding = Rounding::same(8.0);
        ctx.set_visuals(visuals);
    }

    fn start_sync(&mut self, ctx: egui::Context) {
        if self.cfg.hactech_account.trim().is_empty()
            || self.cfg.hactech_password.is_empty()
            || self.cfg.icloud_username.trim().is_empty()
            || self.cfg.icloud_app_password.trim().is_empty()
        {
            self.validation_error =
                Some("Vui lòng điền đầy đủ cả 4 ô thông tin trước khi đồng bộ.".to_string());
            return;
        }

        self.validation_error = None;
        let _ = self.cfg.save();

        self.screen = Screen::Syncing;
        self.progress = 0.02;
        self.logs.clear();
        self.logs.push("Bắt đầu đồng bộ lịch học HACTECH...".to_string());
        self.sync_finished = false;
        self.last_ics_path = None;

        let cfg = self.cfg.clone();
        let (tx, rx) = mpsc::channel();
        self.sync_rx = Some(rx);

        thread::spawn(move || {
            let client = match Client::builder().timeout(Duration::from_secs(30)).build() {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(SyncMessage::Error(format!("Không tạo được HTTP client: {e}")));
                    ctx.request_repaint();
                    return;
                }
            };

            let _ = tx.send(SyncMessage::Progress {
                fraction: 0.08,
                log: format!("Đang đăng nhập cổng sinh viên ({})...", cfg.hactech_account.trim()),
            });
            ctx.request_repaint();

            let (token, display_name) =
                match hactech::login_hactech(&client, &cfg.hactech_account, &cfg.hactech_password) {
                    Ok(v) => v,
                    Err(e) => {
                        let _ = tx.send(SyncMessage::Error(e));
                        ctx.request_repaint();
                        return;
                    }
                };

            let _ = tx.send(SyncMessage::Progress {
                fraction: 0.2,
                log: format!("Đăng nhập thành công: {display_name}"),
            });
            let _ = tx.send(SyncMessage::Progress {
                fraction: 0.25,
                log: "Đang tải lịch học từ sinhvien.hactech.edu.vn...".to_string(),
            });
            ctx.request_repaint();

            let raw_items = match hactech::fetch_schedules(&client, &token) {
                Ok(v) => v,
                Err(e) => {
                    let _ = tx.send(SyncMessage::Error(e));
                    ctx.request_repaint();
                    return;
                }
            };

            let mut events = Vec::new();
            for item in &raw_items {
                if let Ok(ev) = hactech::parse_schedule_item(item) {
                    events.push(ev);
                }
            }
            events.sort_by_key(|e| e.start);

            let _ = tx.send(SyncMessage::Progress {
                fraction: 0.35,
                log: format!("Đã đọc {} buổi học.", events.len()),
            });
            ctx.request_repaint();

            // Xuất file .ics dự phòng cạnh .exe
            let ics_out_path = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("hactech_schedule.ics")))
                .unwrap_or_else(|| PathBuf::from("hactech_schedule.ics"));
            let full_ics =
                hactech::build_full_ics(&events, &cfg.calendar_name, cfg.reminder_minutes);
            let saved_ics = fs::write(&ics_out_path, full_ics)
                .ok()
                .map(|_| ics_out_path.to_string_lossy().to_string());
            if let Some(ref p) = saved_ics {
                let _ = tx.send(SyncMessage::Progress {
                    fraction: 0.38,
                    log: format!("Đã lưu file dự phòng: {p}"),
                });
                ctx.request_repaint();
            }

            let _ = tx.send(SyncMessage::Progress {
                fraction: 0.42,
                log: format!("Đang kết nối iCloud Calendar ('{}')...", cfg.calendar_name),
            });
            ctx.request_repaint();

            let cal_url = match icloud::discover_or_create_calendar(
                &client,
                cfg.icloud_username.trim(),
                cfg.icloud_app_password.trim(),
                cfg.calendar_name.trim(),
            ) {
                Ok(u) => u,
                Err(e) => {
                    let _ = tx.send(SyncMessage::Error(e));
                    ctx.request_repaint();
                    return;
                }
            };

            let _ = tx.send(SyncMessage::Progress {
                fraction: 0.48,
                log: "Đã kết nối iCloud! Bắt đầu đồng bộ từng buổi học...".to_string(),
            });
            ctx.request_repaint();

            let (ok, fail) = icloud::sync_events_to_icloud(
                &client,
                cfg.icloud_username.trim(),
                cfg.icloud_app_password.trim(),
                &cal_url,
                &events,
                cfg.reminder_minutes,
                |idx, total, msg| {
                    let ratio = if total > 0 {
                        idx as f32 / total as f32
                    } else {
                        1.0
                    };
                    let fraction = 0.48 + ratio * 0.52;
                    let _ = tx.send(SyncMessage::Progress { fraction, log: msg });
                    ctx.request_repaint();
                },
            );

            let _ = tx.send(SyncMessage::Done {
                ok,
                fail,
                ics_path: saved_ics,
            });
            ctx.request_repaint();
        });
    }

    fn poll_sync_messages(&mut self) {
        let mut done = false;
        if let Some(ref rx) = self.sync_rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    SyncMessage::Progress { fraction, log } => {
                        self.progress = fraction.clamp(0.0, 1.0);
                        self.logs.push(log);
                    }
                    SyncMessage::Done { ok, fail, ics_path } => {
                        self.progress = 1.0;
                        self.last_ics_path = ics_path;
                        self.logs.push(format!(
                            "Hoàn tất! Đồng bộ thành công: {ok} buổi, lỗi: {fail} buổi."
                        ));
                        self.sync_finished = true;
                        done = true;
                    }
                    SyncMessage::Error(err) => {
                        self.logs.push(format!("LỖI: {err}"));
                        self.sync_finished = true;
                        done = true;
                    }
                }
            }
        }
        if done {
            self.sync_rx = None;
        }
    }

    fn render_main(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let subtle_color = if self.cfg.dark_mode {
            Color32::from_rgb(156, 163, 175)
        } else {
            Color32::from_rgb(120, 120, 120)
        };

        ui.add_space(10.0);

        // Header
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("HACTECH Calendar")
                    .font(FontId::new(22.0, FontFamily::Name("Bold".into())))
                    .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let icon_color = if self.cfg.dark_mode {
                    Color32::from_rgb(250, 204, 21)
                } else {
                    Color32::from_rgb(24, 24, 27)
                };
                if draw_theme_toggle_button(ui, self.cfg.dark_mode, icon_color).clicked() {
                    self.cfg.dark_mode = !self.cfg.dark_mode;
                    let _ = self.cfg.save();
                }
            });
        });

        ui.add_space(36.0);

        // 4 input rows matching Figma layout (strictly aligned left & right edges)
        let label_width = 198.0;
        let gap = 12.0;
        let input_width = (ui.available_width() - label_width - gap).max(200.0);

        form_row(
            ui,
            label_width,
            gap,
            input_width,
            "Tên đăng nhập cổng sinh viên",
            &mut self.cfg.hactech_account,
            false,
            false,
            &mut self.show_guide,
        );
        ui.add_space(10.0);
        form_row(
            ui,
            label_width,
            gap,
            input_width,
            "Mật khẩu cổng sinh viên",
            &mut self.cfg.hactech_password,
            true,
            false,
            &mut self.show_guide,
        );
        ui.add_space(10.0);
        form_row(
            ui,
            label_width,
            gap,
            input_width,
            "Tên đăng nhập iCloud",
            &mut self.cfg.icloud_username,
            false,
            false,
            &mut self.show_guide,
        );
        ui.add_space(10.0);
        form_row(
            ui,
            label_width,
            gap,
            input_width,
            "Mật khẩu ứng dụng",
            &mut self.cfg.icloud_app_password,
            true,
            true,
            &mut self.show_guide,
        );

        ui.add_space(8.0);

        if let Some(ref err) = self.validation_error {
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                ui.label(RichText::new(err).color(BRAND_RED).size(12.5));
            });
            ui.add_space(4.0);
        }

        // Note text matching Figma
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            ui.label(
                RichText::new("Lưu ý: Chỉ dùng cho lịch mặc định của iOS")
                    .color(subtle_color)
                    .size(12.5),
            );
        });

        ui.add_space(6.0);

        // Red Sync button at bottom-right
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let btn = egui::Button::new(
                RichText::new("Đồng bộ")
                    .color(Color32::WHITE)
                    .font(FontId::new(14.5, FontFamily::Name("Bold".into()))),
            )
            .fill(BRAND_RED)
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(8.0))
            .min_size(Vec2::new(118.0, 38.0));

            let resp = ui.add(btn);
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                ui.painter().rect_filled(
                    resp.rect,
                    Rounding::same(8.0),
                    BRAND_RED_HOVER,
                );
                ui.painter().text(
                    resp.rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Đồng bộ",
                    FontId::new(14.5, FontFamily::Name("Bold".into())),
                    Color32::WHITE,
                );
            }
            if resp.clicked() {
                self.start_sync(ctx.clone());
            }
        });
    }

    fn render_syncing(&mut self, ui: &mut egui::Ui) {
        let console_bg = if self.cfg.dark_mode {
            Color32::from_rgb(32, 32, 38)
        } else {
            Color32::from_rgb(224, 224, 224)
        };
        let console_text = if self.cfg.dark_mode {
            Color32::from_rgb(228, 228, 231)
        } else {
            Color32::from_rgb(24, 24, 27)
        };
        let track_bg = if self.cfg.dark_mode {
            Color32::from_rgb(55, 55, 62)
        } else {
            Color32::from_rgb(229, 231, 235)
        };

        ui.add_space(10.0);

        ui.label(
            RichText::new("Tiến trình")
                .font(FontId::new(22.0, FontFamily::Name("Bold".into())))
                .strong(),
        );

        ui.add_space(14.0);

        // Red rounded progress bar + bold percentage
        let percent = (self.progress * 100.0).round() as u32;
        ui.horizontal(|ui| {
            let bar_width = (ui.available_width() - 62.0).max(160.0);
            let bar_height = 14.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(bar_width, bar_height), Sense::hover());
            ui.painter()
                .rect_filled(rect, Rounding::same(7.0), track_bg);
            if self.progress > 0.0 {
                let fill_rect = Rect::from_min_size(
                    rect.min,
                    Vec2::new((rect.width() * self.progress).max(bar_height), bar_height),
                );
                ui.painter()
                    .rect_filled(fill_rect, Rounding::same(7.0), BRAND_RED);
            }
            ui.add_space(10.0);
            ui.label(
                RichText::new(format!("{percent}%"))
                    .font(FontId::new(16.0, FontFamily::Name("Bold".into()))),
            );
        });

        ui.add_space(14.0);

        // Compact rounded console output box pushed up above the button
        let console_height = (ui.available_height() - 82.0).clamp(150.0, 200.0);
        egui::Frame::none()
            .fill(console_bg)
            .rounding(Rounding::same(10.0))
            .inner_margin(Margin::same(12.0))
            .show(ui, |ui| {
                ui.set_min_size(Vec2::new(ui.available_width(), console_height));
                egui::ScrollArea::vertical()
                    .max_height(console_height)
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for line in &self.logs {
                            ui.label(
                                RichText::new(line)
                                    .color(console_text)
                                    .size(12.5),
                            );
                        }
                    });
            });

        ui.add_space(12.0);

        // Back button below console
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if self.sync_finished {
                let back_btn = egui::Button::new(
                    RichText::new("Quay lại")
                        .color(Color32::WHITE)
                        .font(FontId::new(13.5, FontFamily::Name("Bold".into()))),
                )
                .fill(BRAND_RED)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(8.0))
                .min_size(Vec2::new(104.0, 34.0));
                if ui.add(back_btn).clicked() {
                    self.screen = Screen::Main;
                }
            }
        });
    }

    fn render_guide_modal(&mut self, ctx: &egui::Context) {
        if !self.show_guide {
            return;
        }

        let tex_id = self.ensure_guide_texture(ctx).map(|t| (t.id(), t.size_vec2()));
        let mut close_clicked = false;
        let bg_fill = ctx.style().visuals.panel_fill;

        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("hactech_app_password_guide"),
            egui::ViewportBuilder::default()
                .with_title("Hướng dẫn lấy Mật khẩu ứng dụng iCloud")
                .with_inner_size([640.0, 520.0])
                .with_resizable(false),
            |ctx, _class| {
                if ctx.input(|i| i.viewport().close_requested()) {
                    close_clicked = true;
                }
                egui::CentralPanel::default()
                    .frame(egui::Frame::none().fill(bg_fill).inner_margin(Margin::same(16.0)))
                    .show(ctx, |ui| {
                        ui.label(
                            RichText::new("Hướng dẫn lấy Mật khẩu ứng dụng iCloud")
                                .font(FontId::new(18.0, FontFamily::Name("Bold".into()))),
                        );
                        ui.add_space(10.0);
                        if let Some((id, size)) = tex_id {
                            let target_w = 608.0;
                            let target_h = target_w * (size.y / size.x);
                            ui.image(egui::load::SizedTexture::new(
                                id,
                                Vec2::new(target_w, target_h),
                            ));
                        }
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("1. Mở account.apple.com và đăng nhập Apple ID.")
                                .size(13.0),
                        );
                        ui.label(
                            RichText::new(
                                "2. Chọn Sign-In and Security (Đăng nhập và bảo mật).",
                            )
                            .size(13.0),
                        );
                        ui.label(
                            RichText::new(
                                "3. Chọn App-Specific Passwords → bấm dấu + → đặt tên bất kỳ.",
                            )
                            .size(13.0),
                        );
                        ui.label(
                            RichText::new(
                                "4. Sao chép mật khẩu dạng xxxx-xxxx-xxxx-xxxx dán vào app.",
                            )
                            .size(13.0),
                        );
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if ui.button("Mở account.apple.com").clicked() {
                                let _ = std::process::Command::new("cmd")
                                    .args(["/C", "start", "https://account.apple.com"])
                                    .spawn();
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.button("Đóng").clicked() {
                                    close_clicked = true;
                                }
                            });
                        });
                    });
            },
        );

        if close_clicked {
            self.show_guide = false;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn form_row(
    ui: &mut egui::Ui,
    label_width: f32,
    gap: f32,
    input_width: f32,
    label: &str,
    value: &mut String,
    password: bool,
    show_help: bool,
    open_guide: &mut bool,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;

        let (label_rect, _) =
            ui.allocate_exact_size(Vec2::new(label_width, 32.0), Sense::hover());
        let mut label_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(label_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        label_ui.label(RichText::new(label).size(13.5));

        if show_help {
            let mut help_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(label_rect)
                    .layout(Layout::right_to_left(Align::Center)),
            );
            let (rect, resp) = help_ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
            let stroke_color = if resp.hovered() {
                BRAND_RED
            } else {
                help_ui.visuals().text_color()
            };
            help_ui
                .painter()
                .circle_stroke(rect.center(), 7.5, Stroke::new(1.1_f32, stroke_color));
            help_ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "?",
                FontId::proportional(10.5),
                stroke_color,
            );
            if resp.hovered() {
                help_ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp
                .on_hover_text("Xem hướng dẫn lấy Mật khẩu ứng dụng")
                .clicked()
            {
                *open_guide = true;
            }
        }

        ui.add_space(gap);

        let edit = egui::TextEdit::singleline(value)
            .password(password)
            .margin(Margin::symmetric(10.0, 7.0));
        ui.add_sized([input_width, 32.0], edit);
    });
}

fn draw_theme_toggle_button(ui: &mut egui::Ui, dark_mode: bool, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let center = rect.center();

    if dark_mode {
        // Moon icon
        ui.painter().circle_filled(center, 7.0, color);
        let bg = ui.visuals().panel_fill;
        ui.painter()
            .circle_filled(center + Vec2::new(3.5, -2.5), 5.8, bg);
    } else {
        // Sun icon with 8 rays
        ui.painter().circle_filled(center, 4.3, color);
        for i in 0..8 {
            let angle = (i as f32) * std::f32::consts::FRAC_PI_4;
            let dir = Vec2::new(angle.cos(), angle.sin());
            ui.painter().line_segment(
                [center + dir * 6.5, center + dir * 9.5],
                Stroke::new(1.6_f32, color),
            );
        }
    }

    resp.on_hover_text(if dark_mode {
        "Chuyển sang Light mode"
    } else {
        "Chuyển sang Dark mode"
    })
}

fn setup_vietnamese_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    fonts.font_data.insert(
        "google_sans_flex".to_owned(),
        FontData::from_static(FONT_REGULAR_BYTES),
    );
    fonts.font_data.insert(
        "google_sans_flex_bold".to_owned(),
        FontData::from_static(FONT_BOLD_BYTES),
    );

    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "google_sans_flex".to_owned());

    fonts
        .families
        .entry(FontFamily::Name("Bold".into()))
        .or_default()
        .insert(0, "google_sans_flex_bold".to_owned());

    // Keep Segoe UI as fallback for rare characters/symbols
    if let Ok(regular) = fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts
            .font_data
            .insert("segoe_ui".to_owned(), FontData::from_owned(regular));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .push("segoe_ui".to_owned());
        fonts
            .families
            .entry(FontFamily::Name("Bold".into()))
            .or_default()
            .push("segoe_ui".to_owned());
    }

    ctx.set_fonts(fonts);
}

impl eframe::App for HactechApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.apply_theme(ctx);
        self.poll_sync_messages();

        let panel_bg = ctx.style().visuals.panel_fill;
        let tag_color = if self.cfg.dark_mode {
            Color32::from_rgba_unmultiplied(244, 244, 245, 128)
        } else {
            Color32::from_rgba_unmultiplied(17, 17, 17, 128)
        };

        egui::TopBottomPanel::bottom("app_footer")
            .exact_height(30.0)
            .show_separator_line(false)
            .frame(
                egui::Frame::none()
                    .fill(panel_bg)
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(28.0, 6.0)),
            )
            .show(ctx, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new("@ungmanh.06")
                            .font(FontId::new(11.5, FontFamily::Name("Bold".into())))
                            .color(tag_color),
                    );
                });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(Margin::symmetric(28.0, 16.0)),
            )
            .show(ctx, |ui| match self.screen {
                Screen::Main => self.render_main(ui, ctx),
                Screen::Syncing => self.render_syncing(ui),
            });

        self.render_guide_modal(ctx);
    }
}

fn load_app_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(APP_ICON_BYTES).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([580.0, 420.0])
        .with_min_inner_size([540.0, 390.0])
        .with_resizable(false)
        .with_title("HACTECH Calendar");
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "HACTECH Calendar",
        options,
        Box::new(|cc| Ok(Box::new(HactechApp::new(cc)))),
    )
}
