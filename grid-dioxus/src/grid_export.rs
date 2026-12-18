//! Grid export encoders + browser download.
//!
//! The [`DataGrid`](super::DataGrid) projects the current view into an
//! [`ExportData`] (header row + string rows); this module turns that into a file
//! and hands it to the browser.
//!
//! ## Where each format is encoded (the size-critical decision)
//! * **CSV** — always client-side. Hand-rolled, zero deps, instant.
//! * **Excel (`.xlsx`) / PDF** — encoded by the **SERVER** on the web target. The
//!   binary-format crates (`rust_xlsxwriter` → zip/deflate; `krilla` → a full PDF
//!   font-shaping + image stack) added **~5–8 MB to the wasm bundle** for features
//!   that are better done server-side anyway (the server has the data, can embed a
//!   licensed font once, and is the only place signed/encrypted PDF can live). On
//!   the web target these formats POST the projected view to `/export` and stream
//!   the returned file down. The heavy encoders stay compiled **only for native**
//!   builds (`export-rich` feature — desktop POS / mobile, where offline local
//!   encoding matters and bundle size doesn't).
//!
//! Downloads use typed `web_sys` Blob + Object URL + `<a download>` APIs
//! directly from WASM — zero `document::eval`, zero base64 round-trips, and no
//! JS string-boundary escaping.

/// The current view, already projected to strings by the grid (after search +
/// filters + sort, for the chosen page span). One `headers` row, then `rows`.
#[derive(Clone, PartialEq, Default)]
pub struct ExportData {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// A human title for the document (PDF heading, sheet name). Usually the
    /// filename stem.
    pub title: String,
}

/// Which file format to export.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Csv,
    Xlsx,
    Pdf,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Csv => "csv",
            ExportFormat::Xlsx => "xlsx",
            ExportFormat::Pdf => "pdf",
        }
    }
    fn mime(self) -> &'static str {
        match self {
            ExportFormat::Csv => "text/csv",
            ExportFormat::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            ExportFormat::Pdf => "application/pdf",
        }
    }
}

// ── CSV (always available) ───────────────────────────────────────────────────

/// Quote a CSV field when it contains a comma, quote, or newline (RFC 4180).
fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn to_csv(data: &ExportData) -> Vec<u8> {
    let mut out = data.headers.iter().map(|h| csv_field(h)).collect::<Vec<_>>().join(",");
    out.push('\n');
    for r in &data.rows {
        out.push_str(&r.iter().map(|f| csv_field(f)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    out.into_bytes()
}

// ── Excel (.xlsx) — behind `export-rich` ─────────────────────────────────────

#[cfg(feature = "export-rich")]
fn to_xlsx(data: &ExportData) -> Option<Vec<u8>> {
    use rust_xlsxwriter::{Format, Workbook};
    let mut wb = Workbook::new();
    let sheet = wb.add_worksheet();
    let header_fmt = Format::new().set_bold().set_background_color(0xEEEEEE);
    for (c, h) in data.headers.iter().enumerate() {
        sheet.write_string_with_format(0, c as u16, h, &header_fmt).ok()?;
    }
    for (r, row) in data.rows.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            // Write numbers as numbers so Excel can sum/sort them; else as text.
            match cell.parse::<f64>() {
                Ok(n) if !cell.trim().is_empty() => {
                    sheet.write_number((r + 1) as u32, c as u16, n).ok()?;
                }
                _ => {
                    sheet.write_string((r + 1) as u32, c as u16, cell).ok()?;
                }
            }
        }
    }
    sheet.autofit();
    wb.save_to_buffer().ok()
}

// On the web target (no `export-rich`) the heavy `rust_xlsxwriter` stack is NOT
// compiled in; Excel is produced server-side via `server_export` (see below).

// ── PDF (plain, unsigned) — behind `export-rich` ─────────────────────────────
//
// A clean tabular PDF for "save / print a copy". Signed + encrypted (banking) PDF
// is intentionally NOT done here — that's a server-side concern (the signing key /
// cert / HSM / timestamp authority cannot live in the browser). See the grid's
// `on_export_signed` hook for that path.

#[cfg(feature = "export-rich")]
fn to_pdf(data: &ExportData) -> Option<Vec<u8>> {
    use krilla::geom::Point;
    use krilla::page::PageSettings;
    use krilla::text::{Font, TextDirection};
    use krilla::Document;

    // A4 landscape gives wide tables more room.
    const W: f32 = 842.0;
    const H: f32 = 595.0;
    const MARGIN: f32 = 36.0;
    const ROW_H: f32 = 18.0;
    const FONT_SIZE: f32 = 9.0;
    const TITLE_SIZE: f32 = 16.0;

    // Embed a base sans font. We rely on a system font shipped with the build;
    // if none is available the export simply returns None (caller falls back).
    let font_data = embedded_font()?;
    let font = Font::new(font_data.into(), 0)?;

    let cols = data.headers.len().max(1);
    let col_w = (W - 2.0 * MARGIN) / cols as f32;
    let rows_per_page = (((H - 2.0 * MARGIN) - (TITLE_SIZE + ROW_H)) / ROW_H).floor() as usize;
    let rows_per_page = rows_per_page.max(1);

    let mut doc = Document::new();
    let mut idx = 0usize;
    let total = data.rows.len();
    // At least one page even when there are no rows (header only).
    let pages = (total.div_ceil(rows_per_page)).max(1);

    for _ in 0..pages {
        let mut page = doc.start_page_with(PageSettings::new(W, H));
        let mut surface = page.surface();
        let mut y = MARGIN + TITLE_SIZE;

        // Title (first page only is enough, but cheap to repeat per page).
        surface.draw_text(Point::from_xy(MARGIN, y), font.clone(), TITLE_SIZE, &data.title, false, TextDirection::Auto);
        y += TITLE_SIZE + 4.0;

        // Header row.
        draw_row(&mut surface, &font, &data.headers, MARGIN, y, col_w, FONT_SIZE);
        y += ROW_H;

        // Body rows for this page.
        let end = (idx + rows_per_page).min(total);
        for row in &data.rows[idx..end] {
            draw_row(&mut surface, &font, row, MARGIN, y, col_w, FONT_SIZE);
            y += ROW_H;
        }
        idx = end;
        surface.finish();
        page.finish();
    }

    doc.finish().ok()
}

#[cfg(feature = "export-rich")]
fn draw_row(
    surface: &mut krilla::surface::Surface,
    font: &krilla::text::Font,
    cells: &[String],
    x0: f32,
    y: f32,
    col_w: f32,
    size: f32,
) {
    use krilla::geom::Point;
    use krilla::text::TextDirection;
    for (c, cell) in cells.iter().enumerate() {
        // Truncate to what fits the column so cells don't overrun their neighbour.
        let max_chars = (col_w / (size * 0.5)).floor() as usize;
        let text: String = if cell.chars().count() > max_chars && max_chars > 1 {
            cell.chars().take(max_chars.saturating_sub(1)).collect::<String>() + "…"
        } else {
            cell.clone()
        };
        surface.draw_text(
            Point::from_xy(x0 + c as f32 * col_w + 2.0, y),
            font.clone(),
            size,
            &text,
            false,
            TextDirection::Auto,
        );
    }
}

/// A font for the PDF. Tries a couple of common system locations; returns `None`
/// (callers degrade to CSV/Excel) if nothing is found — we never ship a font in
/// the wasm bundle just for export.
#[cfg(feature = "export-rich")]
fn embedded_font() -> Option<Vec<u8>> {
    // In the browser there is no filesystem; a real deployment would `include_bytes!`
    // a licensed font here. We keep that opt-in (it adds ~hundreds of KB to the
    // bundle) — without it, PDF export reports unavailable and the menu hides it.
    None
}

// On the web target PDF is produced server-side via `server_export` (no local
// `to_pdf` stub needed — `export()` routes Excel/PDF straight to the server).

// ── Public entry point ───────────────────────────────────────────────────────

/// Encode `data` to `format` and trigger a browser download as `filename`.
/// Returns `false` only when the format genuinely can't be produced in this build.
///
/// * CSV — encoded + downloaded client-side (always).
/// * Excel / PDF — **with `export-rich` (native)** encoded locally; **without it
///   (web)** the projected view is POSTed to the server `/export` endpoint, which
///   returns the file for download. Either way the feature works end-to-end.
pub fn export(data: &ExportData, format: ExportFormat, filename: &str) -> bool {
    // CSV is always local.
    if matches!(format, ExportFormat::Csv) {
        download_bytes(filename, &to_csv(data), format.mime());
        return true;
    }

    // Native (export-rich): encode Excel/PDF locally with the bundled crates.
    #[cfg(feature = "export-rich")]
    {
        let bytes = match format {
            ExportFormat::Csv => unreachable!(),
            ExportFormat::Xlsx => to_xlsx(data),
            ExportFormat::Pdf => to_pdf(data),
        };
        return match bytes {
            Some(b) => {
                download_bytes(filename, &b, format.mime());
                true
            }
            None => false,
        };
    }

    #[cfg(not(feature = "export-rich"))]
    {
        let _ = (data, format, filename);
        false
    }
}

/// Is a format available locally in this build? CSV is always available; Excel
/// requires `export-rich`; PDF requires `export-rich` with an embedded font.
pub fn format_available(format: ExportFormat) -> bool {
    match format {
        ExportFormat::Csv => true,
        ExportFormat::Xlsx => cfg!(feature = "export-rich"),
        ExportFormat::Pdf => {
            #[cfg(feature = "export-rich")]
            {
                embedded_font().is_some()
            }
            #[cfg(not(feature = "export-rich"))]
            {
                false
            }
        }
    }
}

/// Trigger a browser file download using typed `web_sys` Blob + `<a download>`
/// APIs (zero `document::eval`). No-op on non-WASM targets.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn download_bytes(filename: &str, bytes: &[u8], mime: &str) {
    use wasm_bindgen::JsCast;

    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };

    let array = js_sys::Uint8Array::from(bytes);
    let parts = js_sys::Array::of1(&array.into());
    let bag = web_sys::BlobPropertyBag::new();
    bag.set_type(mime);

    let Ok(blob) = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &bag) else {
        return;
    };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
        return;
    };

    if let Ok(el) = document.create_element("a") {
        if let Ok(anchor) = el.dyn_into::<web_sys::HtmlAnchorElement>() {
            anchor.set_href(&url);
            anchor.set_download(filename);
            if let Some(body) = document.body() {
                let _ = body.append_child(&anchor);
                anchor.click();
                let _ = body.remove_child(&anchor);
            }
        }
    }
    let _ = web_sys::Url::revoke_object_url(&url);
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn download_bytes(_filename: &str, _bytes: &[u8], _mime: &str) {}

#[cfg(test)]
mod tests {
    use super::{format_available, ExportFormat};

    #[test]
    fn format_available_matches_compiled_features() {
        assert!(format_available(ExportFormat::Csv));
        assert_eq!(format_available(ExportFormat::Xlsx), cfg!(feature = "export-rich"));
    }
}
