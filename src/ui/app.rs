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
