//! Layout math for the 同步 window (`win::syncwin`), kept free of Win32 so it is tested
//! on every platform: QR code scaling and drawing rectangles, and the button row.

/// White modules around a QR code, as the spec asks.
pub const QUIET: usize = 4;

/// A QR code scaled to whole device pixels per module, so every module is crisp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QrFit {
    /// device pixels per module
    pub module: i32,
    /// side of the whole white square, quiet zone included
    pub side: i32,
}

/// The largest whole-pixel scale for a `width`-module code (plus quiet zone) that fits
/// in `max_px`; at least 1 pixel per module even if that overflows.
pub fn qr_fit(width: usize, max_px: i32) -> QrFit {
    let total = (width + 2 * QUIET) as i32;
    let module = (max_px / total.max(1)).max(1);
    QrFit { module, side: module * total }
}

/// Dark rectangles `(x, y, w, h)` relative to the white square's top-left corner, one per
/// horizontal run of dark modules (far fewer GDI calls than one per module).
pub fn qr_rects(width: usize, modules: &[bool], module: i32) -> Vec<(i32, i32, i32, i32)> {
    let mut out = Vec::new();
    for (row, line) in modules.chunks(width.max(1)).enumerate() {
        let mut col = 0;
        while col < line.len() {
            if !line[col] {
                col += 1;
                continue;
            }
            let start = col;
            while col < line.len() && line[col] {
                col += 1;
            }
            let x = (start + QUIET) as i32 * module;
            let y = (row + QUIET) as i32 * module;
            out.push((x, y, (col - start) as i32 * module, module));
        }
    }
    out
}

/// Place buttons of the given widths left to right, wrapping to a new row when the next
/// one would pass `inner`. Returns `(x, row)` for each.
pub fn flow(widths: &[i32], inner: i32, gap: i32) -> Vec<(i32, usize)> {
    let (mut x, mut row) = (0, 0);
    let mut out = Vec::with_capacity(widths.len());
    for &w in widths {
        if x > 0 && x + w > inner {
            x = 0;
            row += 1;
        }
        out.push((x, row));
        x += w + gap;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_scales_to_whole_pixels() {
        // a version 5 code (37 modules) in 200 px: 45 modules with the quiet zone -> 4 px each
        assert_eq!(qr_fit(37, 200), QrFit { module: 4, side: 180 });
        // same at 200 % scaling
        assert_eq!(qr_fit(37, 400), QrFit { module: 8, side: 360 });
        assert_eq!(qr_fit(21, 29), QrFit { module: 1, side: 29 });
        assert_eq!(qr_fit(37, 10).module, 1, "never zero");
    }

    #[test]
    fn qr_rects_cover_exactly_the_dark_modules() {
        // 3x3: row 0 = ##., row 1 = .#., row 2 = #.#
        let m = [true, true, false, false, true, false, true, false, true];
        let r = qr_rects(3, &m, 2);
        let q = QUIET as i32 * 2;
        assert_eq!(r, vec![(q, q, 4, 2), (q + 2, q + 2, 2, 2), (q, q + 4, 2, 2), (q + 4, q + 4, 2, 2)]);

        let (w, modules) = zsp_sync::qr_modules(&zsp_sync::RecoveryCode::generate().qr_text()).unwrap();
        let fit = qr_fit(w, 200);
        let rects = qr_rects(w, &modules, fit.module);
        let dark: i32 = rects.iter().map(|r| r.2 / fit.module).sum();
        assert_eq!(dark as usize, modules.iter().filter(|&&d| d).count());
        // everything stays inside the quiet zone
        let inner_end = fit.side - QUIET as i32 * fit.module;
        assert!(rects.iter().all(|&(x, y, w, h)| x >= 4 * fit.module && y >= 4 * fit.module && x + w <= inner_end && y + h <= inner_end));
    }

    #[test]
    fn buttons_wrap() {
        assert_eq!(flow(&[100, 100, 100], 400, 8), vec![(0, 0), (108, 0), (216, 0)]);
        assert_eq!(flow(&[200, 200, 50], 400, 8), vec![(0, 0), (0, 1), (208, 1)]);
        assert_eq!(flow(&[500], 400, 8), vec![(0, 0)], "too wide alone: stays on its row");
    }
}
