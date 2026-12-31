//! Client-side titlebar rendered into the presenter's native Wayland surface.
//!
//! The titlebar is painted with Cairo and Pango so text and controls are
//! anti-aliased and follow the host desktop's font setup. The app icon is
//! exported by the Android window manager as a small premultiplied ARGB raw
//! image, avoiding any image decoding dependency in the presenter.

use std::ffi::c_void;
use std::fs;
use std::os::raw::{c_char, c_double, c_int};
use std::path::Path;

pub const TITLEBAR_HEIGHT: u32 = 40;

const SIDE_MARGIN: f64 = 8.0;
const BUTTON_WIDTH: f64 = 34.0;
const BUTTON_HEIGHT: f64 = 28.0;
const BUTTON_Y: f64 = 6.0;
const BUTTON_GAP: f64 = 4.0;
const BACK_WIDTH: f64 = 32.0;

const ICON_X: f64 = 50.0;
const ICON_Y: f64 = 9.0;
const ICON_SIZE: f64 = 22.0;
const TITLE_X: f64 = 80.0;
const TITLE_GAP: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitlebarHit {
    None,
    Back,
    Drag,
    Minimize,
    Maximize,
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rect {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

impl Rect {
    fn contains(self, x: f64, y: f64) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }
}

#[derive(Debug, Clone, Copy)]
struct Layout {
    back: Rect,
    minimize: Rect,
    maximize: Rect,
    close: Rect,
    icon: Rect,
    title_x: f64,
    title_max_x: f64,
}

fn layout(width: f64) -> Layout {
    let close_x1 = (width - SIDE_MARGIN).max(0.0);
    let close_x0 = close_x1 - BUTTON_WIDTH;
    let maximize_x1 = close_x0 - BUTTON_GAP;
    let maximize_x0 = maximize_x1 - BUTTON_WIDTH;
    let minimize_x1 = maximize_x0 - BUTTON_GAP;
    let minimize_x0 = minimize_x1 - BUTTON_WIDTH;
    Layout {
        back: Rect {
            x0: SIDE_MARGIN,
            y0: BUTTON_Y,
            x1: SIDE_MARGIN + BACK_WIDTH,
            y1: BUTTON_Y + BUTTON_HEIGHT,
        },
        minimize: Rect {
            x0: minimize_x0,
            y0: BUTTON_Y,
            x1: minimize_x1,
            y1: BUTTON_Y + BUTTON_HEIGHT,
        },
        maximize: Rect {
            x0: maximize_x0,
            y0: BUTTON_Y,
            x1: maximize_x1,
            y1: BUTTON_Y + BUTTON_HEIGHT,
        },
        close: Rect {
            x0: close_x0,
            y0: BUTTON_Y,
            x1: close_x1,
            y1: BUTTON_Y + BUTTON_HEIGHT,
        },
        icon: Rect {
            x0: ICON_X,
            y0: ICON_Y,
            x1: ICON_X + ICON_SIZE,
            y1: ICON_Y + ICON_SIZE,
        },
        title_x: TITLE_X,
        title_max_x: (minimize_x0 - TITLE_GAP).max(TITLE_X),
    }
}

pub fn hit_test(x: f64, y: f64, width: f64, back_available: bool) -> TitlebarHit {
    if width <= 0.0 || x < 0.0 || y < 0.0 || x >= width || y >= TITLEBAR_HEIGHT as f64 {
        return TitlebarHit::None;
    }
    let l = layout(width);
    if l.close.contains(x, y) {
        return TitlebarHit::Close;
    }
    if l.maximize.contains(x, y) {
        return TitlebarHit::Maximize;
    }
    if l.minimize.contains(x, y) {
        return TitlebarHit::Minimize;
    }
    if l.back.contains(x, y) {
        return if back_available {
            TitlebarHit::Back
        } else {
            TitlebarHit::None
        };
    }
    TitlebarHit::Drag
}

pub struct IconImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

pub fn load_icon(path: &Path) -> Option<IconImage> {
    let data = fs::read(path).ok()?;
    parse_icon(&data)
}

fn parse_icon(data: &[u8]) -> Option<IconImage> {
    if data.len() < 12 || &data[0..4] != b"DLI1" {
        return None;
    }
    let width = u32::from_le_bytes(data[4..8].try_into().ok()?);
    let height = u32::from_le_bytes(data[8..12].try_into().ok()?);
    if width == 0 || height == 0 || width > 1024 || height > 1024 {
        return None;
    }
    let count = (width as usize).checked_mul(height as usize)?;
    let expected = count.checked_mul(4)?.checked_add(12)?;
    if data.len() != expected {
        return None;
    }
    let mut pixels = Vec::with_capacity(count);
    for chunk in data[12..].chunks_exact(4) {
        pixels.push(u32::from_le_bytes(chunk.try_into().ok()?));
    }
    Some(IconImage {
        width,
        height,
        pixels,
    })
}

#[repr(C)]
struct CairoSurface {
    _private: [u8; 0],
}
#[repr(C)]
struct Cairo {
    _private: [u8; 0],
}
#[repr(C)]
struct CairoPattern {
    _private: [u8; 0],
}
#[repr(C)]
struct PangoLayout {
    _private: [u8; 0],
}
#[repr(C)]
struct PangoFontDescription {
    _private: [u8; 0],
}

#[link(name = "cairo")]
unsafe extern "C" {
    fn cairo_image_surface_create_for_data(
        data: *mut u8,
        format: c_int,
        width: c_int,
        height: c_int,
        stride: c_int,
    ) -> *mut CairoSurface;
    fn cairo_surface_destroy(surface: *mut CairoSurface);
    fn cairo_create(target: *mut CairoSurface) -> *mut Cairo;
    fn cairo_destroy(cr: *mut Cairo);
    fn cairo_save(cr: *mut Cairo);
    fn cairo_restore(cr: *mut Cairo);
    fn cairo_set_source_rgba(cr: *mut Cairo, r: c_double, g: c_double, b: c_double, a: c_double);
    fn cairo_set_source(cr: *mut Cairo, pattern: *mut CairoPattern);
    fn cairo_set_source_surface(
        cr: *mut Cairo,
        surface: *mut CairoSurface,
        x: c_double,
        y: c_double,
    );
    fn cairo_pattern_create_linear(
        x0: c_double,
        y0: c_double,
        x1: c_double,
        y1: c_double,
    ) -> *mut CairoPattern;
    fn cairo_pattern_add_color_stop_rgb(
        pattern: *mut CairoPattern,
        offset: c_double,
        r: c_double,
        g: c_double,
        b: c_double,
    );
    fn cairo_pattern_destroy(pattern: *mut CairoPattern);
    fn cairo_rectangle(cr: *mut Cairo, x: c_double, y: c_double, w: c_double, h: c_double);
    fn cairo_arc(
        cr: *mut Cairo,
        xc: c_double,
        yc: c_double,
        radius: c_double,
        angle1: c_double,
        angle2: c_double,
    );
    fn cairo_new_sub_path(cr: *mut Cairo);
    fn cairo_close_path(cr: *mut Cairo);
    fn cairo_move_to(cr: *mut Cairo, x: c_double, y: c_double);
    fn cairo_line_to(cr: *mut Cairo, x: c_double, y: c_double);
    fn cairo_fill(cr: *mut Cairo);
    fn cairo_stroke(cr: *mut Cairo);
    fn cairo_clip(cr: *mut Cairo);
    fn cairo_paint(cr: *mut Cairo);
    fn cairo_set_line_width(cr: *mut Cairo, width: c_double);
    fn cairo_set_line_cap(cr: *mut Cairo, cap: c_int);
    fn cairo_translate(cr: *mut Cairo, tx: c_double, ty: c_double);
    fn cairo_scale(cr: *mut Cairo, sx: c_double, sy: c_double);
}

#[link(name = "pangocairo-1.0")]
unsafe extern "C" {
    fn pango_cairo_create_layout(cr: *mut Cairo) -> *mut PangoLayout;
    fn pango_cairo_show_layout(cr: *mut Cairo, layout: *mut PangoLayout);
}

#[link(name = "pango-1.0")]
unsafe extern "C" {
    fn pango_font_description_new() -> *mut PangoFontDescription;
    fn pango_font_description_free(desc: *mut PangoFontDescription);
    fn pango_font_description_set_family(desc: *mut PangoFontDescription, family: *const c_char);
    fn pango_font_description_set_weight(desc: *mut PangoFontDescription, weight: c_int);
    fn pango_font_description_set_absolute_size(desc: *mut PangoFontDescription, size: c_double);
    fn pango_layout_set_text(layout: *mut PangoLayout, text: *const c_char, length: c_int);
    fn pango_layout_set_font_description(
        layout: *mut PangoLayout,
        desc: *const PangoFontDescription,
    );
    fn pango_layout_set_width(layout: *mut PangoLayout, width: c_int);
    fn pango_layout_set_ellipsize(layout: *mut PangoLayout, ellipsize: c_int);
    fn pango_layout_set_single_paragraph_mode(layout: *mut PangoLayout, setting: c_int);
    fn pango_layout_get_pixel_size(layout: *mut PangoLayout, width: *mut c_int, height: *mut c_int);
}

#[link(name = "gobject-2.0")]
unsafe extern "C" {
    fn g_object_unref(object: *mut c_void);
}

const PANGO_SCALE: f64 = 1024.0;
const CAIRO_FORMAT_ARGB32: c_int = 0;
const CAIRO_LINE_CAP_ROUND: c_int = 1;
const PANGO_WEIGHT_SEMIBOLD: c_int = 600;
const PANGO_ELLIPSIZE_END: c_int = 3;

unsafe fn rounded_rect(cr: *mut Cairo, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    unsafe {
        cairo_new_sub_path(cr);
        cairo_arc(cr, x + w - r, y + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
        cairo_arc(
            cr,
            x + w - r,
            y + h - r,
            r,
            0.0,
            std::f64::consts::FRAC_PI_2,
        );
        cairo_arc(
            cr,
            x + r,
            y + h - r,
            r,
            std::f64::consts::FRAC_PI_2,
            std::f64::consts::PI,
        );
        cairo_arc(
            cr,
            x + r,
            y + r,
            r,
            std::f64::consts::PI,
            3.0 * std::f64::consts::FRAC_PI_2,
        );
        cairo_close_path(cr);
    }
}

unsafe fn draw_text(
    cr: *mut Cairo,
    text: &str,
    x: f64,
    y: f64,
    size_px: f64,
    weight: c_int,
    color: (f64, f64, f64, f64),
    max_width: Option<f64>,
) -> (i32, i32) {
    let Some(c_text) = std::ffi::CString::new(text).ok() else {
        return (0, 0);
    };
    unsafe {
        let layout = pango_cairo_create_layout(cr);
        if layout.is_null() {
            return (0, 0);
        }
        let desc = pango_font_description_new();
        let family = b"Sans ";
        pango_font_description_set_family(desc, family.as_ptr().cast::<c_char>());
        pango_font_description_set_weight(desc, weight);
        pango_font_description_set_absolute_size(desc, size_px * PANGO_SCALE);
        pango_layout_set_font_description(layout, desc);
        pango_font_description_free(desc);
        pango_layout_set_text(layout, c_text.as_ptr(), -1);
        if let Some(max) = max_width {
            pango_layout_set_width(layout, (max.max(0.0) * PANGO_SCALE) as c_int);
            pango_layout_set_ellipsize(layout, PANGO_ELLIPSIZE_END);
            pango_layout_set_single_paragraph_mode(layout, 1);
        }
        let mut pw = 0;
        let mut ph = 0;
        pango_layout_get_pixel_size(layout, &mut pw, &mut ph);
        cairo_set_source_rgba(cr, color.0, color.1, color.2, color.3);
        cairo_move_to(cr, x, y);
        pango_cairo_show_layout(cr, layout);
        g_object_unref(layout.cast::<c_void>());
        (pw, ph)
    }
}

unsafe fn draw_icon(cr: *mut Cairo, icon: Option<&IconImage>, title: &str, rect: Rect) {
    unsafe {
        if let Some(icon) = icon {
            let surface = cairo_image_surface_create_for_data(
                icon.pixels.as_ptr() as *mut u8,
                CAIRO_FORMAT_ARGB32,
                icon.width as c_int,
                icon.height as c_int,
                (icon.width * 4) as c_int,
            );
            if !surface.is_null() {
                cairo_save(cr);
                rounded_rect(
                    cr,
                    rect.x0,
                    rect.y0,
                    rect.x1 - rect.x0,
                    rect.y1 - rect.y0,
                    5.0,
                );
                cairo_clip(cr);
                cairo_translate(cr, rect.x0, rect.y0);
                cairo_scale(
                    cr,
                    (rect.x1 - rect.x0) / icon.width as f64,
                    (rect.y1 - rect.y0) / icon.height as f64,
                );
                cairo_set_source_surface(cr, surface, 0.0, 0.0);
                cairo_paint(cr);
                cairo_restore(cr);
                cairo_surface_destroy(surface);
                return;
            }
        }
        cairo_save(cr);
        let w = rect.x1 - rect.x0;
        let h = rect.y1 - rect.y0;
        rounded_rect(cr, rect.x0, rect.y0, w, h, 5.0);
        cairo_set_source_rgba(
            cr,
            0x4c as f64 / 255.0,
            0x56 as f64 / 255.0,
            0x6a as f64 / 255.0,
            1.0,
        );
        cairo_fill(cr);
        let initial = title
            .chars()
            .find(|c| !c.is_whitespace())
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "A".to_string());
        let (pw, ph) = draw_text(
            cr,
            &initial,
            0.0,
            0.0,
            12.0,
            PANGO_WEIGHT_SEMIBOLD,
            (1.0, 1.0, 1.0, 0.95),
            None,
        );
        draw_text(
            cr,
            &initial,
            rect.x0 + (w - pw as f64) / 2.0,
            rect.y0 + (h - ph as f64) / 2.0,
            12.0,
            PANGO_WEIGHT_SEMIBOLD,
            (0.93, 0.95, 0.98, 1.0),
            None,
        );
        cairo_restore(cr);
    }
}

pub fn render_titlebar(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    title: &str,
    back_available: bool,
    maximized: bool,
    icon: Option<&IconImage>,
) {
    if width == 0 || height == 0 {
        return;
    }
    let total = width as usize * height as usize;
    if pixels.len() < total {
        return;
    }
    pixels[..total].fill(0xff1e2126);
    let tb_h = TITLEBAR_HEIGHT.min(height);
    let l = layout(width as f64);
    unsafe {
        let surface = cairo_image_surface_create_for_data(
            pixels.as_mut_ptr().cast::<u8>(),
            CAIRO_FORMAT_ARGB32,
            width as c_int,
            tb_h as c_int,
            (width * 4) as c_int,
        );
        if surface.is_null() {
            return;
        }
        let cr = cairo_create(surface);
        if cr.is_null() {
            cairo_surface_destroy(surface);
            return;
        }
        // Subtle vertical gradient for depth, plus a hairline bottom border.
        let pattern = cairo_pattern_create_linear(0.0, 0.0, 0.0, tb_h as f64);
        cairo_pattern_add_color_stop_rgb(
            pattern,
            0.0,
            0x2c as f64 / 255.0,
            0x31 as f64 / 255.0,
            0x39 as f64 / 255.0,
        );
        cairo_pattern_add_color_stop_rgb(
            pattern,
            1.0,
            0x21 as f64 / 255.0,
            0x25 as f64 / 255.0,
            0x2b as f64 / 255.0,
        );
        cairo_rectangle(cr, 0.0, 0.0, width as f64, tb_h as f64);
        cairo_set_source(cr, pattern);
        cairo_fill(cr);
        cairo_pattern_destroy(pattern);
        cairo_set_source_rgba(cr, 1.0, 1.0, 1.0, 0.08);
        cairo_rectangle(cr, 0.0, tb_h as f64 - 1.0, width as f64, 1.0);
        cairo_fill(cr);

        cairo_set_line_cap(cr, CAIRO_LINE_CAP_ROUND);

        // Back button.
        let back_bg_alpha = if back_available { 0.10 } else { 0.035 };
        rounded_rect(
            cr,
            l.back.x0,
            l.back.y0,
            l.back.x1 - l.back.x0,
            l.back.y1 - l.back.y0,
            7.0,
        );
        cairo_set_source_rgba(cr, 1.0, 1.0, 1.0, back_bg_alpha);
        cairo_fill(cr);
        let back_color = if back_available {
            (0.91, 0.93, 0.96, 1.0)
        } else {
            (0.91, 0.93, 0.96, 0.26)
        };
        cairo_set_source_rgba(cr, back_color.0, back_color.1, back_color.2, back_color.3);
        cairo_set_line_width(cr, 1.8);
        let cx = (l.back.x0 + l.back.x1) / 2.0;
        let cy = (l.back.y0 + l.back.y1) / 2.0;
        cairo_move_to(cr, cx + 3.0, cy - 6.0);
        cairo_line_to(cr, cx - 3.0, cy);
        cairo_line_to(cr, cx + 3.0, cy + 6.0);
        cairo_move_to(cr, cx - 3.0, cy);
        cairo_line_to(cr, cx + 8.0, cy);
        cairo_stroke(cr);

        // App icon and title.
        draw_icon(cr, icon, title, l.icon);
        let available = l.title_max_x - l.title_x;
        if available > 24.0 && !title.is_empty() {
            // Measure the layout to vertically center the single line.
            let text_color = (0.90, 0.92, 0.95, 1.0);
            // Draw once at a computed baseline offset. Pango's pixel height for
            // a 13px semibold Sans line is stable enough for centering.
            let y = (tb_h as f64 - 17.0) / 2.0;
            draw_text(
                cr,
                title,
                l.title_x,
                y,
                13.0,
                PANGO_WEIGHT_SEMIBOLD,
                text_color,
                Some(available),
            );
        }

        // Window control glyphs.
        let fg = (0.87, 0.89, 0.93, 1.0);
        cairo_set_source_rgba(cr, fg.0, fg.1, fg.2, fg.3);
        cairo_set_line_width(cr, 1.6);

        let min_cx = (l.minimize.x0 + l.minimize.x1) / 2.0;
        let min_cy = (l.minimize.y0 + l.minimize.y1) / 2.0;
        cairo_move_to(cr, min_cx - 5.0, min_cy + 0.5);
        cairo_line_to(cr, min_cx + 5.0, min_cy + 0.5);
        cairo_stroke(cr);

        let max_cx = (l.maximize.x0 + l.maximize.x1) / 2.0;
        let max_cy = (l.maximize.y0 + l.maximize.y1) / 2.0;
        if maximized {
            rounded_rect(cr, max_cx - 5.5, max_cy - 5.5, 8.5, 8.5, 1.5);
            cairo_stroke(cr);
            rounded_rect(cr, max_cx - 2.5, max_cy - 2.5, 8.5, 8.5, 1.5);
            cairo_stroke(cr);
        } else {
            rounded_rect(cr, max_cx - 5.0, max_cy - 5.0, 10.0, 10.0, 1.5);
            cairo_stroke(cr);
        }

        let close_cx = (l.close.x0 + l.close.x1) / 2.0;
        let close_cy = (l.close.y0 + l.close.y1) / 2.0;
        cairo_move_to(cr, close_cx - 4.5, close_cy - 4.5);
        cairo_line_to(cr, close_cx + 4.5, close_cy + 4.5);
        cairo_move_to(cr, close_cx + 4.5, close_cy - 4.5);
        cairo_line_to(cr, close_cx - 4.5, close_cy + 4.5);
        cairo_stroke(cr);

        cairo_destroy(cr);
        cairo_surface_destroy(surface);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_test_covers_titlebar_controls() {
        let w = 800.0;
        assert_eq!(hit_test(20.0, 20.0, w, true), TitlebarHit::Back);
        assert_eq!(hit_test(20.0, 20.0, w, false), TitlebarHit::None);
        assert_eq!(hit_test(300.0, 20.0, w, false), TitlebarHit::Drag);
        // Close is the rightmost 34px control ending 8px from the edge.
        assert_eq!(hit_test(w - 20.0, 20.0, w, true), TitlebarHit::Close);
        assert_eq!(hit_test(w - 60.0, 20.0, w, true), TitlebarHit::Maximize);
        assert_eq!(hit_test(w - 98.0, 20.0, w, true), TitlebarHit::Minimize);
        assert_eq!(
            hit_test(w - 20.0, TITLEBAR_HEIGHT as f64, w, true),
            TitlebarHit::None
        );
        assert_eq!(hit_test(-1.0, 20.0, w, true), TitlebarHit::None);
    }

    #[test]
    fn hit_test_handles_narrow_windows() {
        let w = 160.0;
        assert_eq!(hit_test(20.0, 20.0, w, true), TitlebarHit::Back);
        assert_eq!(hit_test(w - 20.0, 20.0, w, true), TitlebarHit::Close);
        // Title area is squeezed but drag still works where no control lives.
        assert_eq!(hit_test(41.0, 20.0, w, true), TitlebarHit::Drag);
    }

    #[test]
    fn parses_exported_icon() {
        let mut data = Vec::new();
        data.extend_from_slice(b"DLI1");
        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        for px in [0xff112233u32, 0x80445566u32] {
            data.extend_from_slice(&px.to_le_bytes());
        }
        let icon = parse_icon(&data).unwrap();
        assert_eq!(icon.width, 2);
        assert_eq!(icon.height, 1);
        assert_eq!(icon.pixels, vec![0xff112233, 0x80445566]);
        assert!(parse_icon(b"nope").is_none());
        let mut truncated = data.clone();
        truncated.pop();
        assert!(parse_icon(&truncated).is_none());
    }

    #[test]
    fn renders_titlebar_with_controls() {
        let mut pixels = vec![0u32; 400 * TITLEBAR_HEIGHT as usize];
        render_titlebar(
            &mut pixels,
            400,
            TITLEBAR_HEIGHT,
            "Settings",
            true,
            false,
            None,
        );
        assert_eq!(pixels[0], 0xff2c3139);
        // Right-side button glyph area contains non-background pixels.
        let close_x = 400 - 25;
        let close_y = 20;
        assert_ne!(pixels[close_y * 400 + close_x], 0xff2c3139);
        let mut disabled = vec![0u32; 400 * TITLEBAR_HEIGHT as usize];
        render_titlebar(
            &mut disabled,
            400,
            TITLEBAR_HEIGHT,
            "Settings",
            false,
            false,
            None,
        );
        // Enabled back arrow is visibly brighter than disabled.
        let enabled_px = pixels[20 * 400 + 21];
        let disabled_px = disabled[20 * 400 + 21];
        assert_ne!(enabled_px, disabled_px);
    }
}
