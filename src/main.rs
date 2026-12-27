mod escl;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use eframe::egui::{self, Color32, ColorImage, CornerRadius, RichText, Stroke, TextureHandle, Vec2};
use escl::{ColorMode, PageSize, ScanFormat, ScanOptions, ScanResult, ScannerInfo};

enum WorkerMsg {
    Discovered(Result<ScannerInfo, String>),
    Scanned(Result<ScanResult, String>),
}

struct HistoryItem {
    file_path: PathBuf,
    format: ScanFormat,
    timestamp: String,
    byte_len: usize,
    image_size: Option<[usize; 2]>,
    texture: Option<TextureHandle>,
}

struct HpScanApp {
    scanner: Option<ScannerInfo>,
    discovering: bool,
    scanning: bool,
    status_text: String,
    error_text: Option<String>,

    options: ScanOptions,
    save_dir: PathBuf,
    manual_host: String,
    show_advanced: bool,

    history: Vec<HistoryItem>,
    selected_idx: Option<usize>,

    rx: Receiver<WorkerMsg>,
    tx: mpsc::Sender<WorkerMsg>,
}

impl HpScanApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_style(&cc.egui_ctx);

        let save_dir = dirs::document_dir()
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")))
            .join("Scans");

        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            scanner: None,
            discovering: false,
            scanning: false,
            status_text: "Looking for HP scanner on Wi-Fi…".to_string(),
            error_text: None,
            options: ScanOptions::default(),
            save_dir,
            manual_host: String::new(),
            show_advanced: false,
            history: Vec::new(),
            selected_idx: None,
            rx,
            tx,
        };
        app.start_discovery(cc.egui_ctx.clone());
        app
    }

    fn start_discovery(&mut self, ctx: egui::Context) {
        if self.discovering {
            return;
        }
        self.discovering = true;
        self.error_text = None;
        self.status_text = "Searching for scanner…".to_string();

        let tx = self.tx.clone();
        let manual = if self.manual_host.trim().is_empty() {
            None
        } else {
            Some(self.manual_host.trim().to_string())
        };

        thread::spawn(move || {
            let res = escl::discover_scanner(manual.as_deref());
            let _ = tx.send(WorkerMsg::Discovered(res));
            ctx.request_repaint();
        });
    }

    fn start_scan(&mut self, ctx: egui::Context) {
        if self.scanning {
            return;
        }
        let Some(scanner) = &self.scanner else {
            self.error_text = Some("No scanner connected. Click Refresh to search.".to_string());
            return;
        };

        self.scanning = true;
        self.error_text = None;
        self.status_text = format!(
            "Scanning ({}, {}, {} DPI)…",
            self.options.format.label(),
            self.options.color_mode.label(),
            self.options.dpi
        );

        let tx = self.tx.clone();
        let base_url = scanner.base_url.clone();
        let options = self.options.clone();
        let save_dir = self.save_dir.clone();

        thread::spawn(move || {
            let res = escl::scan_and_save(&base_url, &options, &save_dir);
            let _ = tx.send(WorkerMsg::Scanned(res));
            ctx.request_repaint();
        });
    }

    fn poll_worker(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::Discovered(res) => {
                    self.discovering = false;
                    match res {
                        Ok(info) => {
                            self.status_text = format!("Connected to {}", info.name);
                            self.scanner = Some(info);
                            self.error_text = None;
                        }
                        Err(err) => {
                            self.scanner = None;
                            self.status_text = "Scanner not found".to_string();
                            self.error_text = Some(err);
                        }
                    }
                }
                WorkerMsg::Scanned(res) => {
                    self.scanning = false;
                    match res {
                        Ok(scan) => {
                            let file_name = scan
                                .file_path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| scan.file_path.display().to_string());

                            let (texture, image_size) = if scan.format == ScanFormat::Jpeg {
                                decode_preview_texture(ctx, &file_name, &scan.bytes)
                            } else {
                                (None, None)
                            };

                            self.history.insert(
                                0,
                                HistoryItem {
                                    file_path: scan.file_path,
                                    format: scan.format,
                                    timestamp: scan.timestamp,
                                    byte_len: scan.bytes.len(),
                                    image_size,
                                    texture,
                                },
                            );
                            self.selected_idx = Some(0);
                            self.status_text = format!("Saved {file_name}");
                            self.error_text = None;
                        }
                        Err(err) => {
                            self.status_text = "Scan failed".to_string();
                            self.error_text = Some(err);
                        }
                    }
                }
            }
        }
    }
}

impl eframe::App for HpScanApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_worker(ctx);

        // Keyboard shortcut: Cmd+Enter to scan
        let cmd_enter = ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter));
        if cmd_enter && !self.scanning && self.scanner.is_some() {
            self.start_scan(ctx.clone());
        }

        // Top header bar
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(egui::Margin::symmetric(18, 12))
                    .stroke(Stroke::new(1.0_f32, ctx.style().visuals.widgets.noninteractive.bg_stroke.color)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("HP Scan").size(20.0).strong());
                    ui.add_space(12.0);

                    // Connection status pill
                    let (dot_color, pill_text) = if self.discovering {
                        (Color32::from_rgb(245, 166, 35), "Searching…".to_string())
                    } else if let Some(s) = &self.scanner {
                        (
                            Color32::from_rgb(48, 209, 88),
                            format!("{} • {}", s.name, s.state),
                        )
                    } else {
                        (Color32::from_rgb(255, 69, 58), "Offline".to_string())
                    };

                    egui::Frame::new()
                        .fill(ctx.style().visuals.faint_bg_color)
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                                ui.painter().circle_filled(rect.center(), 4.0, dot_color);
                                ui.label(RichText::new(pill_text).size(12.5));
                            });
                        });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let refresh_btn = ui.add_enabled(
                            !self.discovering && !self.scanning,
                            egui::Button::new("Refresh"),
                        );
                        if refresh_btn.clicked() {
                            self.start_discovery(ctx.clone());
                        }
                    });
                });
            });

        // Left sidebar: Scan button, settings, save folder, history
        egui::SidePanel::left("controls")
            .exact_width(290.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(egui::Margin::same(16))
                    .stroke(Stroke::new(1.0_f32, ctx.style().visuals.widgets.noninteractive.bg_stroke.color)),
            )
            .show(ctx, |ui| {
                // Big Scan Button
                let can_scan = self.scanner.is_some() && !self.scanning && !self.discovering;
                let btn_label = if self.scanning {
                    "Scanning…"
                } else {
                    "Scan Document"
                };

                let scan_btn = egui::Button::new(
                    RichText::new(btn_label)
                        .size(16.0)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(if can_scan {
                    Color32::from_rgb(10, 132, 255)
                } else {
                    Color32::from_rgb(90, 90, 96)
                })
                .corner_radius(CornerRadius::same(10))
                .min_size(Vec2::new(ui.available_width(), 46.0));

                if ui.add_enabled(can_scan, scan_btn).clicked() {
                    self.start_scan(ctx.clone());
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if self.scanning || self.discovering {
                        ui.spinner();
                    }
                    ui.label(RichText::new(&self.status_text).size(12.0).weak());
                });

                if let Some(err) = &self.error_text {
                    ui.add_space(6.0);
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(255, 69, 58, 28))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(err)
                                    .size(11.5)
                                    .color(Color32::from_rgb(255, 105, 97)),
                            );
                        });
                }

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(10.0);

                // Scan Settings
                ui.label(RichText::new("Format").size(12.0).weak());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.options.format, ScanFormat::Jpeg, "JPG (Image)");
                    ui.selectable_value(&mut self.options.format, ScanFormat::Pdf, "PDF");
                });

                ui.add_space(10.0);
                ui.label(RichText::new("Color").size(12.0).weak());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.options.color_mode, ColorMode::Color, "Color");
                    ui.selectable_value(&mut self.options.color_mode, ColorMode::Grayscale, "Grayscale");
                });

                ui.add_space(10.0);
                ui.label(RichText::new("Resolution").size(12.0).weak());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    for dpi in [200u32, 300, 600] {
                        ui.selectable_value(&mut self.options.dpi, dpi, format!("{dpi} DPI"));
                    }
                });

                ui.add_space(10.0);
                ui.label(RichText::new("Page Size").size(12.0).weak());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    for size in [PageSize::A4, PageSize::Letter, PageSize::FullGlass] {
                        ui.selectable_value(&mut self.options.page_size, size, size.label());
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(10.0);

                // Save folder
                ui.label(RichText::new("Save Folder").size(12.0).weak());
                ui.add_space(4.0);
                let display_dir = shorten_home(&self.save_dir);
                ui.label(RichText::new(display_dir).size(12.5).monospace());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Change…").clicked() {
                        if let Some(folder) = rfd::FileDialog::new()
                            .set_directory(&self.save_dir)
                            .pick_folder()
                        {
                            self.save_dir = folder;
                        }
                    }
                    if ui.button("Open Folder").clicked() {
                        let _ = std::fs::create_dir_all(&self.save_dir);
                        let _ = Command::new("open").arg(&self.save_dir).spawn();
                    }
                });

                // Optional manual scanner address
                ui.add_space(10.0);
                let toggle_label = if self.show_advanced {
                    "▾ Scanner Address"
                } else {
                    "▸ Scanner Address"
                };
                if ui.add(egui::Button::new(RichText::new(toggle_label).size(11.5).weak()).frame(false)).clicked() {
                    self.show_advanced = !self.show_advanced;
                }
                if self.show_advanced {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.manual_host)
                                .hint_text("Auto (Bonjour) or IP")
                                .desired_width(175.0),
                        );
                        if ui.button("Connect").clicked() {
                            self.start_discovery(ctx.clone());
                        }
                    });
                }

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);

                // Recent Scans
                ui.label(
                    RichText::new(format!("Recent Scans ({})", self.history.len()))
                        .size(12.0)
                        .weak(),
                );
                ui.add_space(6.0);

                egui::ScrollArea::vertical().show(ui, |ui| {
                    if self.history.is_empty() {
                        ui.label(RichText::new("No scans yet this session.").size(12.0).weak());
                    } else {
                        for (idx, item) in self.history.iter().enumerate() {
                            let selected = self.selected_idx == Some(idx);
                            let name = item
                                .file_path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            let subtitle = format!(
                                "{} • {}",
                                item.format.label(),
                                format_bytes(item.byte_len)
                            );

                            let fill = if selected {
                                Color32::from_rgba_unmultiplied(10, 132, 255, 40)
                            } else {
                                Color32::TRANSPARENT
                            };

                            let resp = egui::Frame::new()
                                .fill(fill)
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(8, 6))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(RichText::new(name).size(12.5).strong());
                                    ui.label(RichText::new(subtitle).size(11.0).weak());
                                })
                                .response
                                .interact(egui::Sense::click());

                            if resp.clicked() {
                                self.selected_idx = Some(idx);
                            }
                        }
                    }
                });
            });

        // Right main pane: Live Preview
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(ctx.style().visuals.extreme_bg_color)
                    .inner_margin(egui::Margin::same(20)),
            )
            .show(ctx, |ui| {
                if let Some(item) = self.selected_idx.and_then(|i| self.history.get(i)) {
                    // Action bar for current scan
                    ui.horizontal(|ui| {
                        let name = item
                            .file_path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        ui.label(RichText::new(name).size(14.0).strong());
                        let dim_text = item
                            .image_size
                            .map(|[w, h]| format!(" • {w}×{h} px"))
                            .unwrap_or_default();
                        ui.label(
                            RichText::new(format!(
                                "• {} • {}{}",
                                item.timestamp,
                                format_bytes(item.byte_len),
                                dim_text
                            ))
                            .size(12.0)
                            .weak(),
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Reveal in Finder").clicked() {
                                let _ = Command::new("open")
                                    .args(["-R"])
                                    .arg(&item.file_path)
                                    .spawn();
                            }
                            if ui.button("Open in Preview").clicked() {
                                let _ = Command::new("open").arg(&item.file_path).spawn();
                            }
                        });
                    });

                    ui.add_space(12.0);

                    if let Some(tex) = &item.texture {
                        let avail = ui.available_size();
                        let tex_size = tex.size_vec2();
                        let scale = (avail.x / tex_size.x)
                            .min(avail.y / tex_size.y)
                            .min(1.0);
                        let draw_size = tex_size * scale;

                        ui.centered_and_justified(|ui| {
                            ui.image((tex.id(), draw_size));
                        });
                    } else {
                        ui.centered_and_justified(|ui| {
                            ui.vertical_centered(|ui| {
                                ui.label(RichText::new("PDF Saved Successfully").size(20.0).strong());
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new(shorten_home(&item.file_path))
                                        .size(13.0)
                                        .monospace()
                                        .weak(),
                                );
                                ui.add_space(14.0);
                                if ui.button("Open PDF").clicked() {
                                    let _ = Command::new("open").arg(&item.file_path).spawn();
                                }
                            });
                        });
                    }
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new("Ready to Scan").size(22.0).strong());
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(
                                    "Place a document on your scanner glass\nand click Scan Document (or press ⌘↩).",
                                )
                                .size(13.5)
                                .weak(),
                            );
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(format!(
                                    "Files save automatically as YYYY-MM-DD_HH-MM-SS.{} in {}",
                                    self.options.format.extension(),
                                    shorten_home(&self.save_dir)
                                ))
                                .size(12.0)
                                .weak(),
                            );
                        });
                    });
                }
            });
    }
}

fn configure_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    ctx.set_style(style);
}

fn decode_preview_texture(
    ctx: &egui::Context,
    name: &str,
    bytes: &[u8],
) -> (Option<TextureHandle>, Option<[usize; 2]>) {
    let Ok(img) = image::load_from_memory(bytes) else {
        return (None, None);
    };
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color_image = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    let tex = ctx.load_texture(name, color_image, egui::TextureOptions::LINEAR);
    (Some(tex), Some(size))
}

fn shorten_home(path: &Path) -> String {
    if let Some(home) = dirs::home_dir() {
        if let Ok(rel) = path.strip_prefix(&home) {
            return format!("~/{}", rel.display());
        }
    }
    path.display().to_string()
}

fn format_bytes(len: usize) -> String {
    if len >= 1_048_576 {
        format!("{:.2} MB", len as f64 / 1_048_576.0)
    } else if len >= 1024 {
        format!("{:.1} KB", len as f64 / 1024.0)
    } else {
        format!("{len} B")
    }
}

fn main() -> eframe::Result<()> {
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("HP Scan")
            .with_inner_size([960.0, 680.0])
            .with_min_inner_size([720.0, 520.0]),
        ..Default::default()
    };

    eframe::run_native(
        "HP Scan",
        native_options,
        Box::new(|cc| Ok(Box::new(HpScanApp::new(cc)))),
    )
}
