use eframe::egui;

use crate::{measure, measure_all, AlgorithmKind, Measurement};

use super::views;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Single,
    Compare,
}

pub struct App {
    pub input_text: String,
    pub input_bytes_override: Option<Vec<u8>>,
    pub selected: AlgorithmKind,
    pub tab: Tab,
    pub last: Option<Measurement>,
    pub last_encoded: Option<Vec<u8>>,
    pub last_decoded: Option<Vec<u8>>,
    pub comparison: Vec<Measurement>,
    pub status: String,
}

impl Default for App {
    fn default() -> Self {
        Self {
            input_text: DEFAULT_SAMPLE.to_string(),
            input_bytes_override: None,
            selected: AlgorithmKind::Lz77,
            tab: Tab::Single,
            last: None,
            last_encoded: None,
            last_decoded: None,
            comparison: Vec::new(),
            status: "Pick an algorithm and click Compress.".to_string(),
        }
    }
}

impl App {
    pub fn run() -> eframe::Result<()> {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1080.0, 720.0])
                .with_min_inner_size([720.0, 480.0])
                .with_title("compression-lab"),
            ..Default::default()
        };
        eframe::run_native(
            "compression-lab",
            options,
            Box::new(|cc| {
                egui_extras::install_image_loaders(&cc.egui_ctx);
                Box::new(App::default())
            }),
        )
    }

    pub fn current_input(&self) -> &[u8] {
        match &self.input_bytes_override {
            Some(b) => b.as_slice(),
            None => self.input_text.as_bytes(),
        }
    }

    pub fn run_selected(&mut self) {
        let input: Vec<u8> = self.current_input().to_vec();
        let m = measure(self.selected, &input);
        let encoded = self.selected.encode(&input).ok();
        let decoded = encoded
            .as_ref()
            .and_then(|e| self.selected.decode(e).ok());
        self.status = if m.roundtrip_ok {
            format!(
                "{}: {} → {} bytes (ratio {:.3}, encode {:.2} ms)",
                m.kind.name(),
                m.original_len,
                m.encoded_len,
                m.ratio(),
                m.encode_micros as f64 / 1000.0,
            )
        } else {
            format!(
                "{}: roundtrip FAILED — {}",
                m.kind.name(),
                m.error.clone().unwrap_or_else(|| "output mismatch".into())
            )
        };
        self.last = Some(m);
        self.last_encoded = encoded;
        self.last_decoded = decoded;
    }

    pub fn load_file(&mut self) {
        let path = match rfd::FileDialog::new().pick_file() {
            Some(p) => p,
            None => return,
        };
        match std::fs::read(&path) {
            Ok(bytes) => {
                let display_name = path.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("file");
                let size = bytes.len();
                if let Ok(s) = std::str::from_utf8(&bytes) {
                    self.input_text = s.to_string();
                    self.input_bytes_override = None;
                } else {
                    self.input_text = format!("(binary file: {} bytes — not shown as text)", size);
                    self.input_bytes_override = Some(bytes);
                }
                self.status = format!("Loaded {} ({} bytes)", display_name, size);
            }
            Err(e) => self.status = format!("Load failed: {e}"),
        }
    }

    pub fn save_encoded(&mut self) {
        let Some(bytes) = &self.last_encoded else {
            self.status = "Nothing to save — run an algorithm first.".into();
            return;
        };
        let suggested = format!("output.{}.bin", self.selected.short_name());
        let path = match rfd::FileDialog::new().set_file_name(&suggested).save_file() {
            Some(p) => p,
            None => return,
        };
        match std::fs::write(&path, bytes) {
            Ok(()) => self.status = format!("Saved {} bytes to {}", bytes.len(), path.display()),
            Err(e) => self.status = format!("Save failed: {e}"),
        }
    }

    pub fn load_sample(&mut self, idx: usize) {
        let samples = crate::samples::all();
        let Some(s) = samples.get(idx) else { return; };
        let bytes = s.load();
        let name = s.name;
        let len = bytes.len();
        if let Ok(text) = std::str::from_utf8(&bytes) {
            self.input_text = text.to_string();
            self.input_bytes_override = None;
        } else {
            self.input_text = format!("(synthetic binary sample: {} bytes)", len);
            self.input_bytes_override = Some(bytes);
        }
        self.status = format!("Sample loaded: {} ({} bytes)", name, len);
    }

    pub fn run_comparison(&mut self) {
        let input: Vec<u8> = self.current_input().to_vec();
        let results = measure_all(&input);
        let best = results
            .iter()
            .filter(|m| m.roundtrip_ok)
            .min_by(|a, b| a.ratio().partial_cmp(&b.ratio()).unwrap_or(std::cmp::Ordering::Equal))
            .map(|m| m.kind);
        self.comparison = results;
        self.status = match best {
            Some(k) => format!("Best ratio on this input: {}", k.name()),
            None => "All algorithms failed.".into(),
        };
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("menubar").show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("Open input…").clicked() {
                        ui.close_menu();
                        self.load_file();
                    }
                    if ui.button("Save encoded output…").clicked() {
                        ui.close_menu();
                        self.save_encoded();
                    }
                    ui.separator();
                    if ui.button("Quit").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                ui.menu_button("Samples", |ui| {
                    let samples = crate::samples::all();
                    for (i, s) in samples.iter().enumerate() {
                        if ui.button(s.name).on_hover_text(s.description).clicked() {
                            ui.close_menu();
                            self.load_sample(i);
                        }
                    }
                });
                ui.menu_button("View", |ui| {
                    ui.selectable_value(&mut self.tab, Tab::Single, "Single algorithm");
                    ui.selectable_value(&mut self.tab, Tab::Compare, "Compare all");
                });
            });
        });

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("compression-lab");
                ui.separator();
                ui.label("a hands-on tour of byte-shrinking tricks");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.selectable_value(&mut self.tab, Tab::Compare, "Compare");
                    ui.selectable_value(&mut self.tab, Tab::Single, "Single");
                });
            });
        });

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Status:");
                ui.monospace(&self.status);
            });
        });

        egui::SidePanel::left("controls").resizable(true).default_width(260.0).show(ctx, |ui| {
            views::controls(self, ui);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            match self.tab {
                Tab::Single => views::main_panel(self, ui),
                Tab::Compare => views::compare_panel(self, ui),
            }
        });
    }
}

const DEFAULT_SAMPLE: &str =
"the quick brown fox jumps over the lazy dog. \
the quick brown fox jumps over the lazy dog. \
the quick brown fox jumps over the lazy dog. \
the quick brown fox jumps over the lazy dog.\n\
\n\
aaaaaaaabbbbbbbbcccccccc\n\
0123456789 0123456789 0123456789\n";
