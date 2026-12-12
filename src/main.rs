// Phase 1: pure-Rust desktop LaTeX to PDF viewer.
// Tectonic runs as a sidecar process; pdfium renders the PDF bytes to egui textures.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{
        mpsc::{self, Receiver, Sender},
        OnceLock,
    },
    time::{Duration, Instant},
};

use eframe::egui;
use pdfium_render::prelude::*;

/// The mirror that answered on this network. Plain HTTP: the host's TLS handshake failed.
const DEFAULT_BUNDLE: &str = "http://ttassets.z13.web.core.windows.net/tlextras-2020.0r0.tar";
const RENDER_DPI: f32 = 150.0;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const ZOOM_MIN: f32 = 0.5;
const ZOOM_MAX: f32 = 2.0;
const ZOOM_STEP: f32 = 0.1;
const AUTO_DELAY: Duration = Duration::from_secs(1);
const WORK_DIR_NAME: &str = "rust-latex-studio";
const FONTCONFIG_DIR_NAME: &str = "rust-latex-studio-fontconfig";

/// Prepended before \documentclass. XeTeX does not know these pdfTeX primitives,
/// but standard Overleaf/pdfLaTeX templates use them.
const XETEX_SHIM: &str = "\\ifdefined\\pdfgentounicode\\else\\newcount\\pdfgentounicode\\fi\n\
\\ifdefined\\pdfglyphtounicode\\else\\def\\pdfglyphtounicode#1#2{}\\fi\n";

const SAMPLE_TEX: &str = r#"\documentclass{article}
\usepackage{amsmath}

\title{Rust \LaTeX{} Converter}
\author{Phase 1}
\date{\today}

\begin{document}
\maketitle

\section{Introduction}
This PDF was typeset by Tectonic and drawn by pdfium, inside a pure-Rust
Windows application.

\section{Mathematics}
The mass-energy relation is
\begin{equation}
  E = mc^2 .
\end{equation}
An inline integral: $\int_0^1 x^2\,dx = \tfrac{1}{3}$.

\begin{align}
  a^2 + b^2 &= c^2 \\
  e^{i\pi} + 1 &= 0 .
\end{align}
\end{document}
"#;

// ---------------------------------------------------------------- theme

struct Palette {
    dark: bool,
    accent: egui::Color32,
    panel: egui::Color32,
    backdrop: egui::Color32,
    border: egui::Color32,
    text: egui::Color32,
    weak: egui::Color32,
    pill_bg: egui::Color32,
    editor_bg: egui::Color32,
    gutter: egui::Color32,
    error_bg: egui::Color32,
    error_border: egui::Color32,
    error_text: egui::Color32,
}

impl Palette {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                accent: egui::Color32::from_rgb(59, 130, 246),
                panel: egui::Color32::from_rgb(24, 24, 27),      // zinc-900
                backdrop: egui::Color32::from_rgb(24, 24, 27),   // #18181b
                border: egui::Color32::from_rgb(45, 45, 51),
                text: egui::Color32::from_rgb(228, 228, 231),
                weak: egui::Color32::from_rgb(148, 148, 158),
                pill_bg: egui::Color32::from_rgb(33, 33, 38),
                editor_bg: egui::Color32::from_rgb(20, 20, 23),
                gutter: egui::Color32::from_rgb(105, 105, 115),
                error_bg: egui::Color32::from_rgb(48, 22, 24),
                error_border: egui::Color32::from_rgb(120, 45, 48),
                error_text: egui::Color32::from_rgb(255, 168, 168),
            }
        } else {
            Self {
                dark,
                accent: egui::Color32::from_rgb(37, 99, 235),
                panel: egui::Color32::from_rgb(250, 250, 251),
                backdrop: egui::Color32::from_rgb(228, 228, 231), // #e4e4e7
                border: egui::Color32::from_rgb(212, 212, 216),
                text: egui::Color32::from_rgb(24, 24, 27),
                weak: egui::Color32::from_rgb(110, 110, 120),
                pill_bg: egui::Color32::from_rgb(238, 238, 241),
                editor_bg: egui::Color32::from_rgb(255, 255, 255),
                gutter: egui::Color32::from_rgb(160, 160, 168),
                error_bg: egui::Color32::from_rgb(254, 236, 236),
                error_border: egui::Color32::from_rgb(240, 180, 180),
                error_text: egui::Color32::from_rgb(150, 30, 30),
            }
        }
    }
}

fn setup_custom_style(ctx: &egui::Context, p: &Palette) {
    let mut style = (*ctx.style()).clone();

    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.window_margin = egui::Margin::same(12.0);
    style.spacing.menu_margin = egui::Margin::same(8.0);
    style.spacing.indent = 18.0;
    style.text_styles = [
        (egui::TextStyle::Heading, egui::FontId::proportional(17.0)),
        (egui::TextStyle::Body, egui::FontId::proportional(14.0)),
        (egui::TextStyle::Monospace, egui::FontId::monospace(14.0)),
        (egui::TextStyle::Button, egui::FontId::proportional(14.0)),
        (egui::TextStyle::Small, egui::FontId::proportional(12.0)),
    ]
    .into();

    let mut v = if p.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = p.panel;
    v.window_fill = p.panel;
    v.extreme_bg_color = p.editor_bg;
    v.faint_bg_color = p.pill_bg;
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.accent.linear_multiply(0.45);
    v.selection.stroke = egui::Stroke::new(1.0_f32, p.text);

    v.widgets.noninteractive.bg_fill = p.panel;
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, p.border);
    v.widgets.noninteractive.rounding = egui::Rounding::same(6.0);

    v.widgets.inactive.bg_fill = p.pill_bg;
    v.widgets.inactive.weak_bg_fill = p.pill_bg;
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, p.border);
    v.widgets.inactive.rounding = egui::Rounding::same(6.0);

    v.widgets.hovered.bg_fill = p.border;
    v.widgets.hovered.weak_bg_fill = p.border;
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, p.accent);
    v.widgets.hovered.rounding = egui::Rounding::same(6.0);

    v.widgets.active.bg_fill = p.border;
    v.widgets.active.weak_bg_fill = p.border;
    v.widgets.active.rounding = egui::Rounding::same(6.0);

    style.visuals = v;
    ctx.set_style(style);
}

// ---------------------------------------------------------------- model

struct Page {
    texture: egui::TextureHandle,
    size_pt: egui::Vec2,
}

#[derive(Clone)]
struct ErrorInfo {
    highlights: Vec<String>,
    log: String,
}

enum Status {
    Ready,
    Compiling,
    Done { secs: f32, pages: usize },
    Failed,
}

struct PageImage {
    image: egui::ColorImage,
    size_pt: egui::Vec2,
}

enum Msg {
    Done {
        pdf: Vec<u8>,
        pages: Vec<PageImage>,
        secs: f32,
    },
    Failed {
        highlights: Vec<String>,
        log: String,
    },
}

struct Job {
    latex: String,
    bundle: String,
}

fn main() -> eframe::Result {
    ensure_fontconfig();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1320.0, 860.0])
            .with_min_inner_size([820.0, 520.0])
            .with_title("Rust LaTeX Studio"),
        ..Default::default()
    };

    eframe::run_native(
        "Rust LaTeX Studio",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}

struct App {
    latex: String,
    bundle: String,
    zoom: f32,
    dark: bool,
    pages: Vec<Page>,
    pdf: Option<Vec<u8>>,
    error: Option<ErrorInfo>,
    status: Status,
    auto: bool,
    auto_due: Option<Instant>,
    last_latex: String,
    job_tx: Sender<Job>,
    msg_rx: Receiver<Msg>,
    generation: u64,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let dark = true;
        setup_custom_style(&cc.egui_ctx, &Palette::new(dark));

        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (msg_tx, msg_rx) = mpsc::channel::<Msg>();
        spawn_worker(cc.egui_ctx.clone(), job_rx, msg_tx);

        let mut app = Self {
            latex: SAMPLE_TEX.to_owned(),
            bundle: DEFAULT_BUNDLE.to_owned(),
            zoom: 1.0,
            dark,
            pages: Vec::new(),
            pdf: None,
            error: None,
            status: Status::Ready,
            auto: false,
            auto_due: None,
            last_latex: String::new(),
            job_tx,
            msg_rx,
            generation: 0,
        };

        app.start_compile(&cc.egui_ctx);
        app
    }

    fn start_compile(&mut self, ctx: &egui::Context) {
        if matches!(self.status, Status::Compiling) {
            return;
        }
        self.status = Status::Compiling;
        self.error = None;
        self.auto_due = None;
        let job = Job {
            latex: self.latex.clone(),
            bundle: self.bundle.clone(),
        };
        if self.job_tx.send(job).is_err() {
            self.status = Status::Failed;
            self.error = Some(ErrorInfo {
                highlights: vec!["Compile worker is not running.".to_owned()],
                log: String::new(),
            });
        }
        ctx.request_repaint();
    }

    fn poll_worker(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.msg_rx.try_recv() {
            match msg {
                Msg::Done { pdf, pages, secs } => {
                    self.generation += 1;
                    self.pages = pages
                        .into_iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let name = format!("page-{}-{i}", self.generation);
                            let texture =
                                ctx.load_texture(name, p.image, egui::TextureOptions::LINEAR);
                            Page {
                                texture,
                                size_pt: p.size_pt,
                            }
                        })
                        .collect();
                    self.status = Status::Done {
                        secs,
                        pages: self.pages.len(),
                    };
                    self.pdf = Some(pdf);
                    self.error = None;
                }
                Msg::Failed { highlights, log } => {
                    self.status = Status::Failed;
                    self.error = Some(ErrorInfo { highlights, log });
                    self.pages.clear();
                    self.pdf = None;
                }
            }
        }
    }

    fn save_pdf(&mut self) {
        let Some(bytes) = &self.pdf else { return };
        let Some(path) = rfd::FileDialog::new()
            .add_filter("PDF", &["pdf"])
            .set_file_name("document.pdf")
            .save_file()
        else {
            return;
        };
        match std::fs::write(&path, bytes) {
            Ok(()) => {
                if let Status::Done { secs, pages } = self.status {
                    self.status = Status::Done { secs, pages };
                }
                self.error = None;
            }
            Err(e) => {
                self.error = Some(ErrorInfo {
                    highlights: vec![format!("Could not save {}: {e}", path.display())],
                    log: String::new(),
                });
                self.status = Status::Failed;
            }
        }
    }

    fn paste_and_compile(&mut self, ctx: &egui::Context) {
        match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(text) if !text.trim().is_empty() => {
                self.latex = text;
                self.start_compile(ctx);
            }
            Ok(_) => {
                self.error = Some(ErrorInfo {
                    highlights: vec!["The clipboard is empty.".to_owned()],
                    log: String::new(),
                });
                self.status = Status::Failed;
            }
            Err(e) => {
                self.error = Some(ErrorInfo {
                    highlights: vec![format!("Could not read the clipboard: {e}")],
                    log: String::new(),
                });
                self.status = Status::Failed;
            }
        }
    }

    fn status_text(&self) -> String {
        match self.status {
            Status::Ready => "Ready".to_owned(),
            Status::Compiling => "Compiling...".to_owned(),
            Status::Done { secs, pages } => {
                let page_word = if pages == 1 { "page" } else { "pages" };
                format!("Compiled in {secs:.1}s \u{2022} {pages} {page_word}")
            }
            Status::Failed => "Compilation failed".to_owned(),
        }
    }

    fn status_color(&self, p: &Palette) -> egui::Color32 {
        match self.status {
            Status::Compiling => egui::Color32::from_rgb(234, 179, 8),
            Status::Done { .. } => egui::Color32::from_rgb(34, 197, 94),
            Status::Failed => egui::Color32::from_rgb(239, 68, 68),
            Status::Ready => p.weak,
        }
    }

    // ------------------------------------------------------------ toolbar

    fn toolbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        let compiling = matches!(self.status, Status::Compiling);
        let has_pdf = self.pdf.is_some();

        ui.horizontal(|ui| {
            let label = if compiling {
                "Compiling..."
            } else {
                "\u{25b6} Compile"
            };
            let compile = egui::Button::new(
                egui::RichText::new(label)
                    .color(egui::Color32::WHITE)
                    .size(14.0),
            )
            .fill(if compiling {
                p.accent.linear_multiply(0.5)
            } else {
                p.accent
            })
            .rounding(egui::Rounding::same(6.0))
            .min_size(egui::vec2(122.0, 32.0));

            if ui
                .add_enabled(!compiling, compile)
                .on_hover_text("Typeset with Tectonic (Ctrl+Enter)")
                .clicked()
            {
                self.start_compile(ctx);
            }

            ui.checkbox(&mut self.auto, "\u{26a1} Auto")
                .on_hover_text("Compile automatically 1 second after you stop typing");

            if ui
                .add(
                    egui::Button::new("\u{1f4cb} Paste & Compile")
                        .min_size(egui::vec2(0.0, 32.0)),
                )
                .on_hover_text("Replace the editor with the clipboard text and compile")
                .clicked()
            {
                self.paste_and_compile(ctx);
            }

            if ui
                .add_enabled(
                    has_pdf,
                    egui::Button::new("\u{1f4be} Save PDF").min_size(egui::vec2(0.0, 32.0)),
                )
                .on_hover_text("Write the compiled PDF to disk (Ctrl+S)")
                .clicked()
            {
                self.save_pdf();
            }

            if ui
                .add(egui::Button::new("\u{1f5d1} Clear").min_size(egui::vec2(0.0, 32.0)))
                .on_hover_text("Empty the editor and remove auxiliary files")
                .clicked()
            {
                self.latex.clear();
                clear_aux_files();
            }

            ui.separator();

            // Zoom: - | 100% | +
            if ui
                .add(egui::Button::new(" \u{2212} ").min_size(egui::vec2(30.0, 30.0)))
                .on_hover_text("Zoom out")
                .clicked()
            {
                self.zoom = (self.zoom - ZOOM_STEP).clamp(ZOOM_MIN, ZOOM_MAX);
            }
            if ui
                .add(egui::Button::new(format!("{:>3.0}%", self.zoom * 100.0)))
                .on_hover_text("Reset zoom to 100%")
                .clicked()
            {
                self.zoom = 1.0;
            }
            if ui
                .add(egui::Button::new(" + ").min_size(egui::vec2(30.0, 30.0)))
                .on_hover_text("Zoom in")
                .clicked()
            {
                self.zoom = (self.zoom + ZOOM_STEP).clamp(ZOOM_MIN, ZOOM_MAX);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let theme_icon = if self.dark { "\u{2600}" } else { "\u{1f319}" };
                if ui
                    .add(egui::Button::new(theme_icon).min_size(egui::vec2(32.0, 30.0)))
                    .on_hover_text(if self.dark {
                        "Switch to light theme"
                    } else {
                        "Switch to dark theme"
                    })
                    .clicked()
                {
                    self.dark = !self.dark;
                    setup_custom_style(ctx, &Palette::new(self.dark));
                }

                ui.add_space(6.0);

                let color = self.status_color(p);
                egui::Frame::none()
                    .fill(p.pill_bg)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .rounding(egui::Rounding::same(12.0))
                    .inner_margin(egui::Margin {
                        left: 10.0,
                        right: 12.0,
                        top: 5.0,
                        bottom: 5.0,
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("\u{25cf}").color(color).size(9.0));
                            ui.label(egui::RichText::new(self.status_text()).size(12.0));
                        });
                    });
            });
        });

        ui.add_space(2.0);
        egui::CollapsingHeader::new(
            egui::RichText::new("Tectonic bundle").size(12.0).color(p.weak),
        )
        .id_salt("bundle_header")
        .default_open(false)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.bundle)
                    .hint_text("Bundle URL or path to a local .tar")
                    .desired_width(ui.available_width())
                    .font(egui::TextStyle::Monospace),
            );
            ui.label(
                egui::RichText::new(
                    "Passed to tectonic as -b. Empty uses Tectonic's default bundle.",
                )
                .size(11.0)
                .color(p.weak),
            );
        });
    }

    // ------------------------------------------------------------- editor

    fn editor_ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let line_count = self.line_count();
        let chars = self.latex.chars().count();

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("main.tex")
                    .monospace()
                    .strong()
                    .size(13.0),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!("{line_count} lines \u{2022} {chars} chars"))
                        .size(11.0)
                        .color(p.weak),
                );
            });
        });
        ui.add_space(2.0);

        let outer = ui.available_size();
        egui::Frame::none()
            .fill(p.editor_bg)
            .stroke(egui::Stroke::new(1.0_f32, p.border))
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin {
                left: 10.0,
                right: 10.0,
                top: 8.0,
                bottom: 8.0,
            })
            .show(ui, |ui| {
                ui.set_min_size(egui::vec2(outer.x - 22.0, outer.y - 18.0));
                egui::ScrollArea::both()
                    .id_salt("editor_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            let gutter: String = (1..=line_count)
                                .map(|n| format!("{n:>4}"))
                                .collect::<Vec<_>>()
                                .join("\n");
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(gutter).monospace().color(p.gutter),
                                )
                                .selectable(false),
                            );
                            ui.add_space(4.0);
                            ui.add(
                                egui::TextEdit::multiline(&mut self.latex)
                                    .code_editor()
                                    .frame(false)
                                    .desired_width(4000.0)
                                    .desired_rows(line_count + 6)
                                    .margin(egui::Margin::ZERO),
                            );
                        });
                    });
            });
    }

    fn line_count(&self) -> usize {
        let n = self.latex.lines().count();
        let n = if self.latex.ends_with('\n') { n + 1 } else { n };
        n.max(1)
    }

    // ------------------------------------------------------------ preview

    fn preview_ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        if let Some(err) = self.error.clone() {
            self.error_card(ui, p, &err);
            ui.add_space(14.0);
        }

        if self.pages.is_empty() {
            ui.centered_and_justified(|ui| {
                if matches!(self.status, Status::Compiling) {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new("Typesetting...").color(p.weak));
                    });
                } else if self.error.is_none() {
                    ui.label(
                        egui::RichText::new("No PDF yet. Press Compile.")
                            .color(p.weak),
                    );
                }
            });
            return;
        }

        let shadow = egui::Color32::from_black_alpha(if p.dark { 90 } else { 35 });
        let page_border = if p.dark {
            egui::Color32::from_rgb(63, 63, 70)
        } else {
            egui::Color32::from_rgb(190, 190, 196)
        };

        egui::ScrollArea::vertical()
            .id_salt("pdf_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for page in &self.pages {
                    let size = page.size_pt * self.zoom;
                    let x = ((ui.available_width() - size.x) * 0.5).max(0.0);
                    ui.horizontal(|ui| {
                        ui.add_space(x);
                        let (rect, _) =
                            ui.allocate_exact_size(size, egui::Sense::hover());
                        let painter = ui.painter();
                        painter.rect_filled(
                            rect.translate(egui::vec2(0.0, 3.0)),
                            3.0,
                            shadow,
                        );
                        painter.rect_filled(rect, 3.0, egui::Color32::WHITE);
                        painter.image(
                            page.texture.id(),
                            rect,
                            egui::Rect::from_min_max(
                                egui::pos2(0.0, 0.0),
                                egui::pos2(1.0, 1.0),
                            ),
                            egui::Color32::WHITE,
                        );
                        painter.rect_stroke(
                            rect,
                            3.0,
                            egui::Stroke::new(1.0_f32, page_border),
                        );
                    });
                    ui.add_space(16.0);
                }
            });
    }

    fn error_card(&mut self, ui: &mut egui::Ui, p: &Palette, err: &ErrorInfo) {
        egui::Frame::none()
            .fill(p.error_bg)
            .stroke(egui::Stroke::new(1.0_f32, p.error_border))
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Compilation failed")
                            .strong()
                            .color(p.error_text)
                            .size(14.0),
                    );
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui
                                .add(egui::Button::new("Copy Log").small())
                                .clicked()
                            {
                                let text = err.log.clone();
                                ui.ctx().copy_text(text);
                            }
                        },
                    );
                });

                ui.add_space(4.0);

                for line in err.highlights.iter().take(12) {
                    ui.label(
                        egui::RichText::new(line)
                            .monospace()
                            .size(12.0)
                            .color(p.error_text),
                    );
                }

                if !err.log.is_empty() {
                    egui::CollapsingHeader::new(
                        egui::RichText::new("Full Tectonic log")
                            .size(11.0)
                            .color(p.weak),
                    )
                    .id_salt("full_log")
                    .default_open(false)
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("log_scroll")
                            .max_height(220.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(&err.log)
                                        .monospace()
                                        .size(11.0)
                                        .color(p.weak),
                                );
                            });
                    });
                }
            });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let p = Palette::new(self.dark);
        setup_custom_style(ctx, &p);

        self.poll_worker(ctx);

        let (compile_key, save_key) = ctx.input(|i| {
            (
                i.modifiers.command && i.key_pressed(egui::Key::Enter),
                i.modifiers.command && i.key_pressed(egui::Key::S),
            )
        });
        if compile_key {
            self.start_compile(ctx);
        }
        if save_key {
            self.save_pdf();
        }

        egui::TopBottomPanel::top("toolbar")
            .frame(
                egui::Frame::none()
                    .fill(p.panel)
                    .inner_margin(egui::Margin {
                        left: 12.0,
                        right: 12.0,
                        top: 8.0,
                        bottom: 8.0,
                    })
                    .stroke(egui::Stroke::new(1.0_f32, p.border)),
            )
            .show(ctx, |ui| self.toolbar(ui, ctx, &p));

        egui::SidePanel::left("editor_panel")
            .resizable(true)
            .default_width(520.0)
            .width_range(320.0..=1000.0)
            .frame(
                egui::Frame::none()
                    .fill(p.panel)
                    .inner_margin(egui::Margin::same(12.0))
                    .stroke(egui::Stroke::new(1.0_f32, p.border)),
            )
            .show(ctx, |ui| self.editor_ui(ui, &p));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(p.backdrop)
                    .inner_margin(egui::Margin::same(16.0)),
            )
            .show(ctx, |ui| self.preview_ui(ui, &p));

        // Live auto-compile: wait AUTO_DELAY after the last edit.
        if self.latex != self.last_latex {
            self.last_latex = self.latex.clone();
            if self.auto && !self.latex.trim().is_empty() {
                self.auto_due = Some(Instant::now() + AUTO_DELAY);
            }
        }
        if let Some(due) = self.auto_due {
            let now = Instant::now();
            if now >= due {
                if !matches!(self.status, Status::Compiling) {
                    self.start_compile(ctx);
                }
            } else {
                ctx.request_repaint_after(due - now);
            }
        }
    }
}

// ---------------------------------------------------------------- worker

/// Find a bundled file next to the executable, two levels up (cargo run from target/debug),
/// or in the current working directory.
fn resolve_asset(rel: &str) -> Option<PathBuf> {
    let rel_path = Path::new(rel);
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(rel_path));
            candidates.push(dir.join("..").join("..").join(rel_path));
        }
    }
    candidates.push(rel_path.to_path_buf());

    candidates.into_iter().find(|p| p.exists())
}

/// Make pdfLaTeX-only preamble commands safe under XeTeX.
fn prepare_source(src: &str) -> String {
    let mut out = String::with_capacity(src.len() + 256);
    out.push_str(XETEX_SHIM);

    for line in src.lines() {
        out.push_str(line);
        out.push('\n');

        let trimmed = line.trim_start();
        let loads_microtype = !trimmed.starts_with('%')
            && (trimmed.contains("\\usepackage") || trimmed.contains("\\RequirePackage"))
            && trimmed.contains("microtype");

        if loads_microtype {
            // microtype redefines \DisableLigatures to raise an error under XeTeX.
            // Replace it as soon as the package is loaded, before the template uses it.
            out.push_str("\\renewcommand{\\DisableLigatures}[2][]{}\n");
        }
    }

    out
}

fn clean_log(raw: &str) -> String {
    raw.lines()
        .filter(|l| !l.contains("Fontconfig error:"))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

fn error_highlights(log: &str) -> Vec<String> {
    let mut out: Vec<String> = log
        .lines()
        .map(|l| l.trim_end())
        .filter(|l| {
            let t = l.trim_start();
            t.starts_with('!') || t.contains("Error:") || t.starts_with("l.")
        })
        .map(|l| l.to_owned())
        .collect();

    if out.is_empty() {
        let lines: Vec<&str> = log.lines().collect();
        out = lines
            .iter()
            .rev()
            .take(10)
            .rev()
            .map(|l| (*l).to_owned())
            .collect();
    }
    out
}

fn spawn_worker(ctx: egui::Context, jobs: Receiver<Job>, msgs: Sender<Msg>) {
    std::thread::spawn(move || {
        let mut pdfium: Option<Pdfium> = None;

        while let Ok(job) = jobs.recv() {
            let result = run_job(&job, &mut pdfium);
            let _ = msgs.send(result);
            ctx.request_repaint();
        }
    });
}

fn work_dir() -> PathBuf {
    std::env::temp_dir().join(WORK_DIR_NAME)
}

/// Remove the auxiliary files, so the next compile starts from scratch.
fn clear_aux_files() {
    let dir = work_dir();
    for name in [
        "main.aux", "main.out", "main.log", "main.toc", "main.pdf", "main.synctex",
    ] {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

/// Tectonic asks fontconfig for a config file that does not exist on Windows and
/// rescans every font on each run. Write one minimal config once and reuse it.
fn ensure_fontconfig() -> Option<PathBuf> {
    static CONF: OnceLock<Option<PathBuf>> = OnceLock::new();
    CONF.get_or_init(|| {
        let dir = std::env::temp_dir().join(FONTCONFIG_DIR_NAME);
        std::fs::create_dir_all(&dir).ok()?;
        let cache_dir = dir.join("cache");
        let fonts_dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_owned());
        let xml = format!(
            "<?xml version=\"1.0\"?>\n\
             <!DOCTYPE fontconfig SYSTEM \"fonts.dtd\">\n\
             <fontconfig>\n\
             \x20 <dir>{fonts_dir}\\Fonts</dir>\n\
             \x20 <cachedir>{cache}</cachedir>\n\
             </fontconfig>\n",
            cache = cache_dir.display()
        );
        let path = dir.join("fonts.conf");
        std::fs::write(&path, xml).ok()?;
        Some(path)
    })
    .clone()
}

fn run_tectonic(dir: &Path, bundle: &str, cache_only: bool) -> std::io::Result<Output> {
    let tectonic =
        resolve_asset("bin/tectonic.exe").unwrap_or_else(|| PathBuf::from("bin/tectonic.exe"));

    let mut cmd = Command::new(&tectonic);
    cmd.arg("--outdir")
        .arg(dir)
        .arg("--color")
        .arg("never")
        .arg("--keep-intermediates");
    if !bundle.is_empty() {
        cmd.arg("-b").arg(bundle);
    }
    if cache_only {
        cmd.arg("--only-cached");
    }
    cmd.arg("main.tex")
        .current_dir(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if let Some(conf) = ensure_fontconfig() {
        cmd.env("FONTCONFIG_FILE", conf);
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd.output()
}

fn output_log(output: &Output) -> String {
    let mut raw = String::from_utf8_lossy(&output.stderr).into_owned();
    let out = String::from_utf8_lossy(&output.stdout);
    if !out.trim().is_empty() {
        if !raw.ends_with('\n') {
            raw.push('\n');
        }
        raw.push_str(&out);
    }
    raw
}

/// The cache-first run fails when a package was never fetched before.
fn looks_like_cache_miss(log: &str) -> bool {
    const NEEDLES: [&str; 7] = [
        "isn't cached",
        "not cached",
        "couldn't get it from the internet",
        "not found",
        "cannot find file",
        "could not find",
        "didn't find",
    ];
    log.lines().any(|line| {
        let lower = line.to_ascii_lowercase();
        NEEDLES.iter().any(|needle| lower.contains(needle))
    })
}

fn run_job(job: &Job, pdfium: &mut Option<Pdfium>) -> Msg {
    // One fixed folder: main.aux/main.out survive, so later compiles need fewer passes.
    let dir = work_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return Msg::Failed {
            highlights: vec![format!("Could not create {}: {e}", dir.display())],
            log: String::new(),
        };
    }

    let source = prepare_source(&job.latex);
    if let Err(e) = std::fs::write(dir.join("main.tex"), source) {
        return Msg::Failed {
            highlights: vec![format!("Could not write main.tex: {e}")],
            log: String::new(),
        };
    }
    // Never show a PDF left over from the previous compile.
    let _ = std::fs::remove_file(dir.join("main.pdf"));

    let bundle = job.bundle.trim().to_owned();
    let started = Instant::now();

    let output = if bundle.is_empty() {
        run_tectonic(&dir, &bundle, false)
    } else {
        let first = run_tectonic(&dir, &bundle, true);
        let miss = match &first {
            Ok(out) => !out.status.success() && looks_like_cache_miss(&output_log(out)),
            Err(_) => false,
        };
        if miss {
            let _ = std::fs::remove_file(dir.join("main.pdf"));
            run_tectonic(&dir, &bundle, false)
        } else {
            first
        }
    };
    let secs = started.elapsed().as_secs_f32();

    let out = match output {
        Ok(o) => o,
        Err(e) => {
            let tectonic = resolve_asset("bin/tectonic.exe")
                .unwrap_or_else(|| PathBuf::from("bin/tectonic.exe"));
            return Msg::Failed {
                highlights: vec![format!(
                    "Could not start Tectonic at {}: {e}",
                    tectonic.display()
                )],
                log: String::new(),
            };
        }
    };

    if !out.status.success() {
        let log = clean_log(&output_log(&out));
        let highlights = error_highlights(&log);
        return Msg::Failed { highlights, log };
    }

    let pdf = match std::fs::read(dir.join("main.pdf")) {
        Ok(b) => b,
        Err(e) => {
            return Msg::Failed {
                highlights: vec![format!("Tectonic made no main.pdf: {e}")],
                log: clean_log(&output_log(&out)),
            };
        }
    };

    match render_pages(&pdf, pdfium) {
        Ok(pages) => Msg::Done { pdf, pages, secs },
        Err(e) => Msg::Failed {
            highlights: vec![e],
            log: clean_log(&output_log(&out)),
        },
    }
}


fn render_pages(bytes: &[u8], cache: &mut Option<Pdfium>) -> Result<Vec<PageImage>, String> {
    if cache.is_none() {
        let lib_dir = resolve_asset("pdfium.dll")
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));

        let bindings =
            Pdfium::bind_to_library(Pdfium::pdfium_platform_library_name_at_path(&lib_dir))
                .or_else(|_| Pdfium::bind_to_system_library())
                .map_err(|e| {
                    format!(
                        "Could not load pdfium.dll.\nLooked in: {}\nError: {e}",
                        lib_dir.display()
                    )
                })?;
        *cache = Some(Pdfium::new(bindings));
    }

    let pdfium = cache.as_ref().expect("pdfium was just bound");
    let doc = pdfium
        .load_pdf_from_byte_slice(bytes, None)
        .map_err(|e| format!("pdfium could not open the PDF: {e}"))?;

    let mut pages = Vec::new();
    for (index, page) in doc.pages().iter().enumerate() {
        let width_pt = page.width().value;
        let target_width = (width_pt / 72.0 * RENDER_DPI).round().max(1.0) as Pixels;

        let bitmap = page
            .render_with_config(&PdfRenderConfig::new().set_target_width(target_width))
            .map_err(|e| format!("pdfium could not render page {}: {e}", index + 1))?;

        let w = bitmap.width() as usize;
        let h = bitmap.height() as usize;
        let image = egui::ColorImage::from_rgba_unmultiplied([w, h], &bitmap.as_rgba_bytes());

        pages.push(PageImage {
            image,
            size_pt: egui::vec2(w as f32 / RENDER_DPI * 72.0, h as f32 / RENDER_DPI * 72.0),
        });
    }

    if pages.is_empty() {
        return Err("The PDF has no pages.".to_owned());
    }
    Ok(pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overleaf_resume_compiles() {
        let resume = r#"\documentclass[a4paper,11pt]{article}
\usepackage[T1]{fontenc}
\usepackage[utf8]{inputenc}
\usepackage{lmodern}
\usepackage{microtype}
\DisableLigatures{encoding = *, family = *}
\input{glyphtounicode}
\pdfgentounicode=1
\begin{document}
\section*{Ali Tayyab}
Resume test with \textbf{bold} and math $E=mc^2$.
\end{document}
"#;
        let prepared = prepare_source(resume);
        assert!(prepared.contains("\\newcount\\pdfgentounicode"));
        assert!(prepared.contains("\\renewcommand{\\DisableLigatures}[2][]{}"));

        let dir = std::env::temp_dir().join("rust-converter-app-shim-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.tex"), prepared).unwrap();

        let tectonic = resolve_asset("bin/tectonic.exe")
            .unwrap_or_else(|| PathBuf::from("bin/tectonic.exe"));

        let output = Command::new(&tectonic)
            .arg("--outdir")
            .arg(&dir)
            .arg("--color")
            .arg("never")
            .arg("-b")
            .arg(DEFAULT_BUNDLE)
            .arg("main.tex")
            .current_dir(&dir)
            .output()
            .expect("run tectonic");

        let log = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.status.success(), "tectonic failed:\n{log}");

        let pdf = std::fs::read(dir.join("main.pdf")).expect("main.pdf");
        assert!(pdf.starts_with(b"%PDF"), "output is not a PDF");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
