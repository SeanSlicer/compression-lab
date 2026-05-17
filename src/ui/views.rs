use eframe::egui::{self, Color32, RichText, Rounding, Sense, Stroke};

use crate::{AlgorithmKind, Measurement};

use super::app::{App, Tab};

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

    let action_label = match app.tab {
        Tab::Single => "Compress / decompress",
        Tab::Compare => "Run all algorithms",
    };
    if ui.button(action_label).clicked() {
        match app.tab {
            Tab::Single => app.run_selected(),
            Tab::Compare => app.run_comparison(),
        }
    }
    if ui.button("Clear input").clicked() {
        app.input_text.clear();
        app.input_bytes_override = None;
        app.last = None;
        app.last_encoded = None;
        app.last_decoded = None;
        app.comparison.clear();
        app.status = "Cleared.".into();
    }

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);

    match app.tab {
        Tab::Single => {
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
        Tab::Compare => {
            if !app.comparison.is_empty() {
                ui.heading("Result");
                let original_len = app.comparison
                    .iter()
                    .map(|m| m.original_len)
                    .max()
                    .unwrap_or(0);
                labelled(ui, "Original bytes", &original_len.to_string());
                labelled(ui, "Algorithms run", &app.comparison.len().to_string());
                let best = app.comparison
                    .iter()
                    .filter(|m| m.roundtrip_ok)
                    .min_by(|a, b| a.ratio().partial_cmp(&b.ratio()).unwrap_or(std::cmp::Ordering::Equal));
                if let Some(b) = best {
                    labelled(ui, "Best", b.kind.name());
                    labelled(ui, "Best bytes out", &b.encoded_len.to_string());
                    labelled(ui, "Best ratio", &format!("{:.3}", b.ratio()));
                }
            }
        }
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

pub fn compare_panel(app: &mut App, ui: &mut egui::Ui) {
    ui.heading("Input");
    egui::ScrollArea::vertical()
        .id_source("cmp_input_scroll")
        .max_height(160.0)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut app.input_text)
                    .desired_rows(6)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace),
            );
        });

    ui.add_space(8.0);
    ui.separator();
    ui.add_space(8.0);

    ui.heading("Algorithms side-by-side");
    if app.comparison.is_empty() {
        ui.label(RichText::new("Click \"Run all algorithms\" in the sidebar to fill this in.").italics().weak());
        return;
    }

    let original_len = app.comparison.iter().map(|m| m.original_len).max().unwrap_or(0);
    if original_len == 0 {
        ui.label(RichText::new("(empty input)").italics().weak());
        return;
    }

    ui.horizontal(|ui| {
        ui.label(RichText::new("Original bytes:").weak());
        ui.monospace(RichText::new(original_len.to_string()).strong());
        ui.add_space(12.0);
        ui.label(RichText::new(
            "Compare each algorithm's \"Bytes out\" to this — anything larger means the algorithm grew the input."
        ).weak().italics());
    });
    ui.add_space(6.0);

    // Header row.
    egui::Grid::new("compare_grid")
        .num_columns(6)
        .spacing([16.0, 6.0])
        .striped(true)
        .show(ui, |ui| {
            ui.label(RichText::new("Algorithm").strong());
            ui.label(RichText::new("Bytes out").strong());
            ui.label(RichText::new("Ratio").strong());
            ui.label(RichText::new("Encode").strong());
            ui.label(RichText::new("Decode").strong());
            ui.label(RichText::new("OK").strong());
            ui.end_row();

            for m in &app.comparison {
                ui.label(m.kind.name());
                ui.monospace(format!("{}", m.encoded_len));
                ratio_bar(ui, m, original_len);
                ui.monospace(format!("{:>8.2} ms", m.encode_micros as f64 / 1000.0));
                ui.monospace(format!("{:>8.2} ms", m.decode_micros as f64 / 1000.0));
                if m.roundtrip_ok {
                    ui.label(RichText::new("✓").color(Color32::from_rgb(80, 180, 100)));
                } else {
                    ui.label(RichText::new("✗").color(Color32::from_rgb(220, 80, 80)));
                }
                ui.end_row();
            }
        });

    ui.add_space(8.0);
    ui.separator();
    ui.label(RichText::new(
        "A ratio > 1.0 means the algorithm made the input larger \
         (expected on incompressible / very short data — headers cost bytes too)."
    ).weak().italics());
}

fn ratio_bar(ui: &mut egui::Ui, m: &Measurement, original_len: usize) {
    let ratio = m.ratio();
    let width = 180.0_f32;
    let height = 16.0_f32;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());

    let painter = ui.painter_at(rect);
    // background = original size (full width)
    painter.rect(rect, Rounding::same(3.0), Color32::from_gray(40), Stroke::NONE);

    let clamped = ratio.clamp(0.0, 1.5);
    let fill_w = (width * (clamped / 1.5)).clamp(0.0, width);
    let fill_rect = egui::Rect::from_min_size(rect.min, egui::vec2(fill_w, height));
    let color = if ratio <= 0.4 {
        Color32::from_rgb(70, 170, 90)
    } else if ratio <= 0.8 {
        Color32::from_rgb(180, 170, 50)
    } else {
        Color32::from_rgb(200, 90, 80)
    };
    painter.rect(fill_rect, Rounding::same(3.0), color, Stroke::NONE);

    // Reference tick at ratio = 1.0
    let tick_x = rect.min.x + width * (1.0 / 1.5);
    painter.line_segment(
        [egui::pos2(tick_x, rect.min.y), egui::pos2(tick_x, rect.max.y)],
        Stroke::new(1.0, Color32::WHITE),
    );

    let _ = original_len; // tick reserved for future absolute scaling
    let label_pos = egui::pos2(rect.max.x + 6.0, rect.center().y);
    painter.text(
        label_pos,
        egui::Align2::LEFT_CENTER,
        format!("{:.3}", ratio),
        egui::TextStyle::Monospace.resolve(ui.style()),
        ui.visuals().text_color(),
    );
    // reserve space for the label so it doesn't overlap the next column
    ui.allocate_exact_size(egui::vec2(56.0, height), Sense::hover());
}

#[allow(dead_code)]
fn _avoid_unused_warning(k: AlgorithmKind) -> &'static str {
    k.name()
}
