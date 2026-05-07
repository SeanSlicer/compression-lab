use eframe::egui::{self, RichText};

use crate::AlgorithmKind;

use super::app::App;

pub fn controls(app: &mut App, ui: &mut egui::Ui) {
    ui.heading("Algorithm");
    egui::ComboBox::from_id_source("algo")
        .selected_text(app.selected.name())
        .show_ui(ui, |ui| {
            for k in AlgorithmKind::ALL {
                ui.selectable_value(&mut app.selected, k, k.name());
            }
        });

    ui.add_space(4.0);
    ui.label(RichText::new(app.selected.family()).weak());
    ui.label(RichText::new(app.selected.one_liner()).italics());

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);

    if ui.button("Compress / decompress").clicked() {
        app.run_selected();
    }
    if ui.button("Clear input").clicked() {
        app.input_text.clear();
        app.input_bytes_override = None;
        app.last = None;
        app.last_encoded = None;
        app.last_decoded = None;
        app.status = "Cleared.".into();
    }

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);

    if let Some(m) = &app.last {
        ui.heading("Result");
        labelled(ui, "Original bytes", &m.original_len.to_string());
        labelled(ui, "Encoded bytes", &m.encoded_len.to_string());
        labelled(ui, "Ratio", &format!("{:.3}", m.ratio()));
        labelled(ui, "Bits per byte", &format!("{:.3}", m.bits_per_byte()));
        labelled(ui, "Encode time", &format!("{:.2} ms", m.encode_micros as f64 / 1000.0));
        labelled(ui, "Decode time", &format!("{:.2} ms", m.decode_micros as f64 / 1000.0));
        let ok = if m.roundtrip_ok { "✓ ok" } else { "✗ FAILED" };
        labelled(ui, "Roundtrip", ok);
    }
}

fn labelled(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).weak());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.monospace(value);
        });
    });
}

pub fn main_panel(app: &mut App, ui: &mut egui::Ui) {
    ui.heading("Input");
    ui.label("Type or paste UTF-8 text below. Tip: try a long repetitive string vs. random gibberish.");
    egui::ScrollArea::vertical()
        .id_source("input_scroll")
        .max_height(220.0)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut app.input_text)
                    .desired_rows(8)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace),
            );
        });

    ui.add_space(8.0);
    ui.separator();
    ui.add_space(8.0);

    ui.heading("Encoded output");
    match (&app.last, &app.last_encoded) {
        (Some(m), Some(enc)) => {
            ui.label(format!(
                "{} bytes (ratio {:.3})",
                enc.len(),
                m.ratio()
            ));
            egui::ScrollArea::vertical()
                .id_source("hex_scroll")
                .max_height(200.0)
                .show(ui, |ui| {
                    ui.monospace(hex_dump(enc, 16, 256));
                });
        }
        _ => {
            ui.label(RichText::new("(no output yet)").italics().weak());
        }
    }
}

fn hex_dump(bytes: &[u8], cols: usize, max_rows: usize) -> String {
    let mut s = String::new();
    let rows = (bytes.len() + cols - 1) / cols;
    let shown = rows.min(max_rows);
    for r in 0..shown {
        let start = r * cols;
        let end = (start + cols).min(bytes.len());
        s.push_str(&format!("{:08x}  ", start));
        for i in start..end {
            s.push_str(&format!("{:02x} ", bytes[i]));
        }
        for _ in end..start + cols {
            s.push_str("   ");
        }
        s.push_str(" |");
        for i in start..end {
            let c = bytes[i];
            s.push(if (0x20..0x7f).contains(&c) { c as char } else { '.' });
        }
        s.push_str("|\n");
    }
    if rows > shown {
        s.push_str(&format!("... ({} more rows)\n", rows - shown));
    }
    s
}
