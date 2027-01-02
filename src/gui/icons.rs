//! Spójne, równe ikony wektorowe Cairo w stylu Calcite (wzorowane na CrystalDE/calcite i Amethyst).
//!
//! Każda ikona jest rysowana bezpośrednio przez `gtk4::cairo` do `gdk4::MemoryTexture` (HiDPI 2×),
//! bez SVG/glycin i bez zależności od motywu ikon w systemie. Wszystkie glify używają identycznej
//! siatki `24×24`, `stroke-width = 1.9`, `LineCap::Round`, `LineJoin::Round`.

use {
    gtk4::{
        Align, Box as GtkBox, Image, Orientation,
        cairo::{self, Context, Format, ImageSurface, LineCap, LineJoin, LinearGradient, RadialGradient},
        gdk, glib, prelude::*,
    },
    std::f64::consts::FRAC_PI_2,
};

/// Glify używane w kafelkach `tile(...)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Home,
    Desktop,
    Documents,
    Downloads,
    Pictures,
    Music,
    Videos,
    Folder,
    Computer,
    Display,
    Window,
    Lock,
    Usb,
    Camera,
    AppGrid,
    File,
    User,
    Recent,
    Drive,
    Network,
    Eject,
    Plus,
}

/// Monochromatyczne ikony paska narzędzi i przycisków pomocniczych.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarIcon {
    Back,
    Forward,
    Up,
    Search,
    Eye,
    FolderNew,
    Edit,
    Check,
    Grid,
    List,
    Info,
}

fn hex(h: &str) -> (f64, f64, f64) {
    let s = h.trim_start_matches('#');
    let ch = |i: usize| u8::from_str_radix(s.get(i..i + 2).unwrap_or("80"), 16).unwrap_or(128);
    (
        f64::from(ch(0)) / 255.0,
        f64::from(ch(2)) / 255.0,
        f64::from(ch(4)) / 255.0,
    )
}

fn render_texture(w_px: i32, h_px: i32, draw: impl FnOnce(&Context)) -> gdk::Texture {
    let mut surface = ImageSurface::create(Format::ARgb32, w_px, h_px).expect("cairo surface");
    {
        let cr = Context::new(&surface).expect("cairo context");
        draw(&cr);
    }
    surface.flush();
    let stride = surface.stride() as usize;
    let bytes = surface.take_data().expect("cairo surface data");
    let vec = bytes.as_ref().to_vec();
    gdk::MemoryTexture::new(
        w_px,
        h_px,
        gdk::MemoryFormat::B8g8r8a8Premultiplied,
        &glib::Bytes::from_owned(vec),
        stride,
    )
    .upcast()
}

fn rounded_rect(cr: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, std::f64::consts::PI);
    cr.arc(x + r, y + r, r, std::f64::consts::PI, 3.0 * FRAC_PI_2);
    cr.close_path();
}

fn tile_colors(color: &str) -> (&'static str, &'static str) {
    match color {
        "blue" => ("#55a6ff", "#2a72e5"),
        "green" => ("#4fd08a", "#1f9d5c"),
        "orange" => ("#ffb04d", "#ea7317"),
        "violet" => ("#b58cff", "#7a48d8"),
        _ => ("#9da1b0", "#656a7a"),
    }
}

fn draw_glyph(cr: &Context, glyph: Glyph) {
    cr.set_line_width(1.9);
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);

    match glyph {
        Glyph::Home => {
            cr.move_to(3.5, 11.2);
            cr.line_to(12.0, 4.0);
            cr.line_to(20.5, 11.2);
            let _ = cr.stroke();
            cr.move_to(5.5, 10.2);
            cr.line_to(5.5, 19.0);
            cr.arc_negative(7.0, 19.0, 1.5, std::f64::consts::PI, FRAC_PI_2);
            cr.line_to(17.0, 20.5);
            cr.arc_negative(17.0, 19.0, 1.5, FRAC_PI_2, 0.0);
            cr.line_to(18.5, 10.2);
            let _ = cr.stroke();
        }
        Glyph::Desktop | Glyph::Display => {
            rounded_rect(cr, 3.0, 4.4, 18.0, 12.4, 2.5);
            let _ = cr.stroke();
            cr.move_to(8.8, 20.4);
            cr.line_to(15.2, 20.4);
            cr.move_to(12.0, 16.8);
            cr.line_to(12.0, 20.4);
            let _ = cr.stroke();
        }
        Glyph::Documents => {
            cr.move_to(6.8, 3.5);
            cr.line_to(13.6, 3.5);
            cr.line_to(18.0, 7.9);
            cr.line_to(18.0, 19.0);
            cr.arc(16.5, 19.0, 1.5, 0.0, FRAC_PI_2);
            cr.line_to(6.8, 20.5);
            cr.arc(6.8, 19.0, 1.5, FRAC_PI_2, std::f64::consts::PI);
            cr.line_to(5.3, 5.0);
            cr.arc(6.8, 5.0, 1.5, std::f64::consts::PI, 3.0 * FRAC_PI_2);
            cr.close_path();
            let _ = cr.stroke();
            cr.move_to(13.4, 3.5);
            cr.line_to(13.4, 8.0);
            cr.line_to(18.0, 8.0);
            let _ = cr.stroke();
            cr.move_to(8.8, 12.4);
            cr.line_to(14.8, 12.4);
            cr.move_to(8.8, 15.8);
            cr.line_to(12.8, 15.8);
            let _ = cr.stroke();
        }
        Glyph::Downloads => {
            cr.move_to(12.0, 4.2);
            cr.line_to(12.0, 14.8);
            cr.move_to(7.5, 10.6);
            cr.line_to(12.0, 15.1);
            cr.line_to(16.5, 10.6);
            cr.move_to(5.0, 19.5);
            cr.line_to(19.0, 19.5);
            let _ = cr.stroke();
        }
        Glyph::Pictures => {
            rounded_rect(cr, 3.5, 4.5, 17.0, 15.0, 2.8);
            let _ = cr.stroke();
            cr.new_sub_path();
            cr.arc(9.0, 9.8, 1.6, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
            cr.move_to(7.2, 19.2);
            cr.line_to(13.6, 12.6);
            cr.line_to(15.2, 12.6);
            cr.line_to(20.2, 17.4);
            let _ = cr.stroke();
        }
        Glyph::Music => {
            cr.move_to(9.5, 17.2);
            cr.line_to(9.5, 6.6);
            cr.line_to(18.5, 4.7);
            cr.line_to(18.5, 15.3);
            let _ = cr.stroke();
            cr.new_sub_path();
            cr.arc(7.1, 17.5, 2.4, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
            cr.new_sub_path();
            cr.arc(16.1, 15.6, 2.4, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
        }
        Glyph::Videos => {
            rounded_rect(cr, 3.0, 5.5, 13.4, 13.0, 2.5);
            let _ = cr.stroke();
            cr.move_to(16.4, 10.1);
            cr.line_to(21.0, 7.5);
            cr.line_to(21.0, 16.5);
            cr.line_to(16.4, 13.9);
            cr.close_path();
            let _ = cr.stroke();
        }
        Glyph::Folder => {
            cr.move_to(5.5, 5.5);
            cr.line_to(9.7, 5.5);
            cr.line_to(11.7, 7.7);
            cr.line_to(18.5, 7.7);
            cr.arc(18.5, 9.7, 2.0, 3.0 * FRAC_PI_2, 0.0);
            cr.line_to(20.5, 17.3);
            cr.arc(18.5, 17.3, 2.0, 0.0, FRAC_PI_2);
            cr.line_to(5.5, 19.3);
            cr.arc(5.5, 17.3, 2.0, FRAC_PI_2, std::f64::consts::PI);
            cr.line_to(3.5, 7.5);
            cr.arc(5.5, 7.5, 2.0, std::f64::consts::PI, 3.0 * FRAC_PI_2);
            cr.close_path();
            let _ = cr.stroke();
        }
        Glyph::Computer => {
            rounded_rect(cr, 4.0, 4.2, 16.0, 10.8, 2.2);
            let _ = cr.stroke();
            cr.move_to(2.8, 19.0);
            cr.line_to(21.2, 19.0);
            cr.move_to(9.5, 19.0);
            cr.line_to(10.2, 15.0);
            cr.move_to(14.5, 19.0);
            cr.line_to(13.8, 15.0);
            let _ = cr.stroke();
        }
        Glyph::Window => {
            rounded_rect(cr, 3.2, 4.5, 17.6, 15.0, 2.6);
            let _ = cr.stroke();
            cr.move_to(3.2, 9.2);
            cr.line_to(20.8, 9.2);
            let _ = cr.stroke();
            cr.arc(6.8, 6.85, 0.8, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
            cr.arc(9.8, 6.85, 0.8, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
        }
        Glyph::Lock => {
            rounded_rect(cr, 5.0, 10.8, 14.0, 9.4, 2.6);
            let _ = cr.stroke();
            cr.move_to(8.0, 10.8);
            cr.line_to(8.0, 8.0);
            cr.arc(12.0, 8.0, 4.0, std::f64::consts::PI, 0.0);
            cr.line_to(16.0, 10.8);
            let _ = cr.stroke();
            cr.move_to(12.0, 14.6);
            cr.line_to(12.0, 16.5);
            let _ = cr.stroke();
        }
        Glyph::Usb => {
            cr.move_to(12.0, 4.0);
            cr.line_to(12.0, 18.8);
            cr.move_to(9.2, 6.8);
            cr.line_to(12.0, 4.0);
            cr.line_to(14.8, 6.8);
            cr.move_to(12.0, 14.8);
            cr.line_to(16.2, 12.2);
            cr.line_to(16.2, 9.6);
            cr.move_to(12.0, 16.4);
            cr.line_to(7.8, 14.1);
            cr.line_to(7.8, 11.4);
            let _ = cr.stroke();
            rounded_rect(cr, 6.5, 8.8, 2.6, 2.6, 0.5);
            let _ = cr.stroke();
            cr.new_sub_path();
            cr.arc(16.2, 8.3, 1.3, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
            cr.new_sub_path();
            cr.arc(12.0, 19.6, 1.3, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
        }
        Glyph::Camera => {
            rounded_rect(cr, 3.0, 6.0, 13.0, 12.0, 2.6);
            let _ = cr.stroke();
            cr.move_to(16.0, 10.2);
            cr.line_to(20.6, 7.6);
            cr.line_to(20.6, 16.4);
            cr.line_to(16.0, 13.8);
            cr.close_path();
            let _ = cr.stroke();
            cr.new_sub_path();
            cr.arc(9.5, 12.0, 2.2, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
        }
        Glyph::AppGrid => {
            rounded_rect(cr, 4.0, 4.0, 6.6, 6.6, 2.0);
            let _ = cr.stroke();
            rounded_rect(cr, 13.4, 4.0, 6.6, 6.6, 2.0);
            let _ = cr.stroke();
            rounded_rect(cr, 4.0, 13.4, 6.6, 6.6, 2.0);
            let _ = cr.stroke();
            rounded_rect(cr, 13.4, 13.4, 6.6, 6.6, 2.0);
            let _ = cr.stroke();
        }
        Glyph::File => {
            cr.move_to(6.8, 3.5);
            cr.line_to(13.6, 3.5);
            cr.line_to(18.2, 8.1);
            cr.line_to(18.2, 19.0);
            cr.arc(16.7, 19.0, 1.5, 0.0, FRAC_PI_2);
            cr.line_to(6.8, 20.5);
            cr.arc(6.8, 19.0, 1.5, FRAC_PI_2, std::f64::consts::PI);
            cr.line_to(5.3, 5.0);
            cr.arc(6.8, 5.0, 1.5, std::f64::consts::PI, 3.0 * FRAC_PI_2);
            cr.close_path();
            let _ = cr.stroke();
            cr.move_to(13.5, 3.5);
            cr.line_to(13.5, 8.2);
            cr.line_to(18.2, 8.2);
            let _ = cr.stroke();
        }
        Glyph::Recent => {
            cr.new_sub_path();
            cr.arc(12.0, 12.0, 8.4, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
            cr.move_to(12.0, 7.4);
            cr.line_to(12.0, 12.0);
            cr.line_to(15.2, 14.0);
            let _ = cr.stroke();
        }
        Glyph::Drive => {
            rounded_rect(cr, 3.4, 6.0, 17.2, 12.0, 3.0);
            let _ = cr.stroke();
            cr.move_to(3.4, 13.0);
            cr.line_to(20.6, 13.0);
            let _ = cr.stroke();
            cr.new_sub_path();
            cr.arc(16.8, 15.5, 0.9, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
        }
        Glyph::Network => {
            cr.new_sub_path();
            cr.arc(12.0, 12.0, 8.4, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
            cr.move_to(3.6, 12.0);
            cr.line_to(20.4, 12.0);
            cr.move_to(12.0, 3.6);
            cr.curve_to(6.8, 8.6, 6.8, 15.4, 12.0, 20.4);
            cr.curve_to(17.2, 15.4, 17.2, 8.6, 12.0, 3.6);
            let _ = cr.stroke();
        }
        Glyph::Eject => {
            cr.move_to(12.0, 5.0);
            cr.line_to(19.0, 13.5);
            cr.line_to(5.0, 13.5);
            cr.close_path();
            let _ = cr.stroke();
            cr.move_to(5.0, 18.5);
            cr.line_to(19.0, 18.5);
            let _ = cr.stroke();
        }
        Glyph::Plus => {
            cr.move_to(12.0, 5.5);
            cr.line_to(12.0, 18.5);
            cr.move_to(5.5, 12.0);
            cr.line_to(18.5, 12.0);
            let _ = cr.stroke();
        }
        Glyph::User => {
            cr.new_sub_path();
            cr.arc(12.0, 8.4, 3.6, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
            cr.new_sub_path();
            cr.arc(
                12.0,
                20.0,
                7.0,
                std::f64::consts::PI * 1.08,
                std::f64::consts::PI * 1.92,
            );
            let _ = cr.stroke();
        }
    }
}

fn draw_toolbar_icon(cr: &Context, icon: ToolbarIcon) {
    cr.set_line_width(1.9);
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    match icon {
        ToolbarIcon::Back => {
            cr.move_to(14.5, 5.5);
            cr.line_to(8.0, 12.0);
            cr.line_to(14.5, 18.5);
            let _ = cr.stroke();
        }
        ToolbarIcon::Forward => {
            cr.move_to(9.5, 5.5);
            cr.line_to(16.0, 12.0);
            cr.line_to(9.5, 18.5);
            let _ = cr.stroke();
        }
        ToolbarIcon::Up => {
            cr.move_to(12.0, 19.0);
            cr.line_to(12.0, 5.5);
            cr.move_to(6.5, 11.0);
            cr.line_to(12.0, 5.5);
            cr.line_to(17.5, 11.0);
            let _ = cr.stroke();
        }
        ToolbarIcon::Search => {
            cr.new_sub_path();
            cr.arc(10.8, 10.8, 6.2, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
            cr.move_to(15.5, 15.5);
            cr.line_to(20.0, 20.0);
            let _ = cr.stroke();
        }
        ToolbarIcon::Eye => {
            cr.move_to(2.6, 12.0);
            cr.curve_to(6.2, 6.0, 17.8, 6.0, 21.4, 12.0);
            cr.curve_to(17.8, 18.0, 6.2, 18.0, 2.6, 12.0);
            cr.close_path();
            let _ = cr.stroke();
            cr.new_sub_path();
            cr.arc(12.0, 12.0, 2.7, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
        }
        ToolbarIcon::FolderNew => {
            draw_glyph(cr, Glyph::Folder);
            cr.move_to(12.0, 10.9);
            cr.line_to(12.0, 15.9);
            cr.move_to(9.5, 13.4);
            cr.line_to(14.5, 13.4);
            let _ = cr.stroke();
        }
        ToolbarIcon::Edit => {
            cr.move_to(4.6, 19.4);
            cr.line_to(8.4, 18.6);
            cr.line_to(18.2, 8.8);
            cr.line_to(15.2, 5.8);
            cr.line_to(5.4, 15.6);
            cr.close_path();
            let _ = cr.stroke();
            cr.move_to(13.0, 8.0);
            cr.line_to(16.0, 11.0);
            let _ = cr.stroke();
        }
        ToolbarIcon::Grid => {
            for (x, y) in [(4.0, 4.0), (13.4, 4.0), (4.0, 13.4), (13.4, 13.4)] {
                rounded_rect(cr, x, y, 6.6, 6.6, 1.8);
                let _ = cr.stroke();
            }
        }
        ToolbarIcon::List => {
            for y in [6.0, 12.0, 18.0] {
                cr.move_to(9.0, y);
                cr.line_to(20.0, y);
                let _ = cr.stroke();
                cr.new_sub_path();
                cr.arc(4.6, y, 1.2, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
        }
        ToolbarIcon::Info => {
            rounded_rect(cr, 3.5, 4.5, 17.0, 15.0, 2.8);
            let _ = cr.stroke();
            cr.move_to(14.5, 4.5);
            cr.line_to(14.5, 19.5);
            let _ = cr.stroke();
        }
        ToolbarIcon::Check => {
            cr.move_to(5.0, 12.6);
            cr.line_to(9.6, 17.2);
            cr.line_to(19.0, 7.8);
            let _ = cr.stroke();
        }
    }
}

/// Równa ikona wektorowa glifu w wybranym kolorze.
pub fn glyph_image(glyph: Glyph, color_hex: &str, size: i32) -> Image {
    let px = (size * 2).max(24);
    let (r, g, b) = hex(color_hex);
    let tex = render_texture(px, px, |cr| {
        let s = px as f64 / 24.0;
        cr.scale(s, s);
        cr.set_source_rgb(r, g, b);
        draw_glyph(cr, glyph);
    });
    Image::builder()
        .paintable(&tex)
        .pixel_size(size)
        .halign(Align::Center)
        .valign(Align::Center)
        .build()
}

/// Kolorowy kafelek Calcite (promień 30%, pionowy gradient, górny połysk)
/// z idealnie wyśrodkowaną białą ikoną wektorową Cairo.
pub fn tile(glyph: Glyph, color: &str, size: i32) -> GtkBox {
    let px = (size * 2).max(48);
    let (top_h, bot_h) = tile_colors(color);
    let (tr, tg, tb) = hex(top_h);
    let (br, bg, bb) = hex(bot_h);

    let tex = render_texture(px, px, |cr| {
        let w = px as f64;
        let rad = w * 0.28;

        // Tło gradientowe kafelka
        let grad = LinearGradient::new(0.0, 0.0, 0.0, w);
        grad.add_color_stop_rgb(0.0, tr, tg, tb);
        grad.add_color_stop_rgb(1.0, br, bg, bb);
        rounded_rect(cr, 0.0, 0.0, w, w, rad);
        let _ = cr.set_source(&grad);
        let _ = cr.fill();

        // Delikatny wewnętrzny połysk u góry
        rounded_rect(cr, 1.0, 1.0, w - 2.0, w - 2.0, (rad - 1.0).max(2.0));
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.24);
        cr.set_line_width(1.6);
        let _ = cr.stroke();

        // Biały glif optycznie wyśrodkowany (58% rozmiaru kafelka)
        let icon_span = w * 0.58;
        let offset = (w - icon_span) * 0.5;
        let scale = icon_span / 24.0;
        cr.save().ok();
        cr.translate(offset, offset);
        cr.scale(scale, scale);
        cr.set_source_rgb(1.0, 1.0, 1.0);
        draw_glyph(cr, glyph);
        cr.restore().ok();
    });

    let img = Image::builder()
        .paintable(&tex)
        .pixel_size(size)
        .halign(Align::Center)
        .valign(Align::Center)
        .build();

    let box_ = GtkBox::builder()
        .orientation(Orientation::Vertical)
        .width_request(size)
        .height_request(size)
        .halign(Align::Center)
        .valign(Align::Center)
        .hexpand(false)
        .vexpand(false)
        .build();
    box_.append(&img);
    box_
}

/// Monochromatyczna ikona paska narzędzi w kolorze tekstu motywu.
pub fn toolbar_icon(icon: ToolbarIcon, is_light: bool, size: i32) -> Image {
    let px = (size * 2).max(28);
    let (r, g, b) = if is_light {
        hex("#16181f")
    } else {
        hex("#f4f4f7")
    };
    let tex = render_texture(px, px, |cr| {
        let s = px as f64 / 24.0;
        cr.scale(s, s);
        cr.set_source_rgb(r, g, b);
        draw_toolbar_icon(cr, icon);
    });
    Image::builder()
        .paintable(&tex)
        .pixel_size(size)
        .halign(Align::Center)
        .valign(Align::Center)
        .build()
}

/// Dopracowany niebieski folder macOS (wzorowany 1:1 na `Amethyst/data/folder.svg`).
pub fn folder_icon(size: i32) -> Image {
    let px = (size * 2).max(48);
    let tex = render_texture(px, px, |cr| {
        let s = px as f64 / 128.0;
        cr.scale(s, s);
        cr.translate(0.0, 10.0);

        // Tylna zakładka
        let gb = LinearGradient::new(0.0, 10.0, 0.0, 96.0);
        let (tr, tg, tb) = hex("#3f8fe6");
        let (br, bg, bb) = hex("#2566bd");
        gb.add_color_stop_rgb(0.0, tr, tg, tb);
        gb.add_color_stop_rgb(1.0, br, bg, bb);

        cr.new_path();
        cr.move_to(18.0, 12.0);
        cr.line_to(45.0, 12.0);
        cr.curve_to(50.0, 12.0, 52.0, 14.0, 56.0, 18.0);
        cr.line_to(62.0, 24.0);
        cr.line_to(110.0, 24.0);
        cr.arc(110.0, 34.0, 10.0, 3.0 * FRAC_PI_2, 0.0);
        cr.line_to(120.0, 86.0);
        cr.arc(110.0, 86.0, 10.0, 0.0, FRAC_PI_2);
        cr.line_to(18.0, 96.0);
        cr.arc(18.0, 86.0, 10.0, FRAC_PI_2, std::f64::consts::PI);
        cr.line_to(8.0, 22.0);
        cr.arc(18.0, 22.0, 10.0, std::f64::consts::PI, 3.0 * FRAC_PI_2);
        cr.close_path();
        let _ = cr.set_source(&gb);
        let _ = cr.fill();

        // Przednia ścianka
        let gf = LinearGradient::new(0.0, 34.0, 0.0, 96.0);
        let (fr, fg, fb) = hex("#8fcbff");
        let (er, eg, eb) = hex("#4a97ee");
        gf.add_color_stop_rgb(0.0, fr, fg, fb);
        gf.add_color_stop_rgb(1.0, er, eg, eb);
        rounded_rect(cr, 8.0, 34.0, 112.0, 62.0, 10.0);
        let _ = cr.set_source(&gf);
        let _ = cr.fill();

        // Połysk na górnej krawędzi
        rounded_rect(cr, 10.0, 35.5, 108.0, 2.2, 1.1);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.50);
        let _ = cr.fill();
    });
    Image::builder()
        .paintable(&tex)
        .pixel_size(size)
        .halign(Align::Center)
        .valign(Align::Center)
        .build()
}

/// Równa ikona pliku z zagiętym rogiem i kolorem akcentu według typu MIME.
pub fn file_icon(content_type: Option<&str>, size: i32) -> Image {
    let ct = content_type.unwrap_or("").to_ascii_lowercase();
    let (top_h, bot_h, kind) = if ct.starts_with("image/") {
        ("#b58cff", "#7a48d8", 1)
    } else if ct.starts_with("video/") || ct.starts_with("audio/") {
        ("#ffb04d", "#ea7317", 2)
    } else if ct.contains("zip")
        || ct.contains("tar")
        || ct.contains("archive")
        || ct.contains("compressed")
        || ct.contains("gzip")
    {
        ("#4fd08a", "#1f9d5c", 3)
    } else if ct.contains("pdf") {
        ("#ff837c", "#dc3c34", 0)
    } else if ct.contains("rust")
        || ct.contains("json")
        || ct.contains("toml")
        || ct.contains("xml")
        || ct.contains("javascript")
        || ct.contains("python")
        || ct.starts_with("text/")
    {
        ("#55a6ff", "#2a72e5", 0)
    } else {
        ("#9da1b0", "#656a7a", 0)
    };

    let px = (size * 2).max(48);
    let (tr, tg, tb) = hex(top_h);
    let (br, bg, bb) = hex(bot_h);

    let tex = render_texture(px, px, |cr| {
        let s = px as f64 / 24.0;
        cr.scale(s, s);

        let g = LinearGradient::new(0.0, 2.5, 0.0, 21.6);
        g.add_color_stop_rgb(0.0, tr, tg, tb);
        g.add_color_stop_rgb(1.0, br, bg, bb);

        cr.move_to(6.2, 2.5);
        cr.line_to(13.6, 2.5);
        cr.line_to(19.0, 7.9);
        cr.line_to(19.0, 19.6);
        cr.arc(17.0, 19.6, 2.0, 0.0, FRAC_PI_2);
        cr.line_to(6.2, 21.6);
        cr.arc(6.2, 19.6, 2.0, FRAC_PI_2, std::f64::consts::PI);
        cr.line_to(4.2, 4.5);
        cr.arc(6.2, 4.5, 2.0, std::f64::consts::PI, 3.0 * FRAC_PI_2);
        cr.close_path();
        let _ = cr.set_source(&g);
        let _ = cr.fill();

        // Zagięty róg
        cr.move_to(13.6, 2.5);
        cr.line_to(13.6, 6.6);
        cr.arc_negative(15.0, 6.6, 1.4, std::f64::consts::PI, FRAC_PI_2);
        cr.line_to(19.0, 8.0);
        cr.close_path();
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.36);
        let _ = cr.fill();

        cr.set_source_rgba(1.0, 1.0, 1.0, 0.90);
        cr.set_line_width(1.5);
        cr.set_line_cap(LineCap::Round);
        cr.set_line_join(LineJoin::Round);

        match kind {
            1 => {
                cr.arc(10.0, 13.8, 1.35, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
                cr.move_to(7.8, 18.2);
                cr.line_to(10.9, 15.0);
                cr.line_to(13.1, 17.1);
                cr.line_to(14.8, 15.5);
                cr.line_to(16.6, 18.2);
                cr.close_path();
                let _ = cr.fill();
            }
            2 => {
                cr.move_to(10.2, 13.0);
                cr.line_to(15.4, 15.8);
                cr.line_to(10.2, 18.6);
                cr.close_path();
                let _ = cr.fill();
            }
            3 => {
                rounded_rect(cr, 10.2, 12.2, 3.6, 6.2, 0.9);
                let _ = cr.fill();
            }
            _ => {
                cr.move_to(8.4, 14.0);
                cr.line_to(15.2, 14.0);
                cr.move_to(8.4, 17.1);
                cr.line_to(12.8, 17.1);
                let _ = cr.stroke();
            }
        }
    });

    Image::builder()
        .paintable(&tex)
        .pixel_size(size)
        .halign(Align::Center)
        .valign(Align::Center)
        .build()
}

/// Estetyczny podgląd ekranu macOS do kart wyboru w `ScreenCast`.
pub fn monitor_preview(index: usize, width: i32, height: i32) -> gtk4::Picture {
    let (c1, c2, c3) = match index % 3 {
        0 => ("#1d315c", "#32589b", "#5c438a"),
        1 => ("#163b47", "#1f6a7d", "#334d85"),
        _ => ("#332152", "#593887", "#874a7e"),
    };
    let (r1, g1, b1) = hex(c1);
    let (r2, g2, b2) = hex(c2);
    let (r3, g3, b3) = hex(c3);
    let num = (index + 1).to_string();

    let pw = (width * 2).max(280);
    let ph = (height * 2).max(160);

    let tex = render_texture(pw, ph, |cr| {
        let sx = pw as f64 / 220.0;
        let sy = ph as f64 / 128.0;
        cr.scale(sx, sy);

        // Tapeta gradientowa
        let wp = LinearGradient::new(0.0, 0.0, 220.0, 128.0);
        wp.add_color_stop_rgb(0.0, r1, g1, b1);
        wp.add_color_stop_rgb(0.52, r2, g2, b2);
        wp.add_color_stop_rgb(1.0, r3, g3, b3);
        rounded_rect(cr, 0.0, 0.0, 220.0, 128.0, 11.0);
        let _ = cr.set_source(&wp);
        let _ = cr.fill();

        // Miękka poświata
        let gl = RadialGradient::new(158.0, 28.0, 4.0, 158.0, 28.0, 100.0);
        gl.add_color_stop_rgba(0.0, 1.0, 1.0, 1.0, 0.24);
        gl.add_color_stop_rgba(1.0, 1.0, 1.0, 1.0, 0.0);
        rounded_rect(cr, 0.0, 0.0, 220.0, 128.0, 11.0);
        let _ = cr.set_source(&gl);
        let _ = cr.fill();

        // Górny pasek systemu (przycięty w zaokrągleniu)
        cr.save().ok();
        rounded_rect(cr, 0.0, 0.0, 220.0, 128.0, 11.0);
        cr.clip();
        cr.rectangle(0.0, 0.0, 220.0, 13.0);
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.24);
        let _ = cr.fill();
        cr.restore().ok();

        cr.arc(14.0, 6.5, 2.2, 0.0, std::f64::consts::TAU);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.65);
        let _ = cr.fill();
        rounded_rect(cr, 182.0, 4.5, 28.0, 4.0, 2.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.45);
        let _ = cr.fill();

        // Szklane okno na środku ekranu
        rounded_rect(cr, 52.0, 34.0, 116.0, 60.0, 7.0);
        cr.set_source_rgba(0.09, 0.095, 0.115, 0.36);
        let _ = cr.fill();
        rounded_rect(cr, 61.0, 43.0, 44.0, 5.0, 2.5);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.36);
        let _ = cr.fill();
        rounded_rect(cr, 61.0, 54.0, 84.0, 4.0, 2.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.18);
        let _ = cr.fill();
        rounded_rect(cr, 61.0, 63.0, 64.0, 4.0, 2.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.14);
        let _ = cr.fill();

        // Mini dock
        rounded_rect(cr, 66.0, 108.0, 88.0, 11.0, 5.5);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.28);
        let _ = cr.fill();

        // Plakietka z numerem monitora
        cr.arc(19.0, 28.0, 10.5, 0.0, std::f64::consts::TAU);
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.50);
        let _ = cr.fill();
        cr.select_font_face("Inter", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
        cr.set_font_size(12.0);
        cr.set_source_rgb(1.0, 1.0, 1.0);
        if let Ok(ext) = cr.text_extents(&num) {
            cr.move_to(
                19.0 - (ext.width() * 0.5 + ext.x_bearing()),
                28.0 - (ext.height() * 0.5 + ext.y_bearing()),
            );
            let _ = cr.show_text(&num);
        }

        // Subtelna ramka
        rounded_rect(cr, 0.75, 0.75, 218.5, 126.5, 10.5);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.16);
        cr.set_line_width(1.2);
        let _ = cr.stroke();
    });

    let pic = gtk4::Picture::for_paintable(&tex);
    pic.set_size_request(width, height);
    pic.set_can_shrink(true);
    pic.set_halign(Align::Center);
    pic.set_valign(Align::Center);
    pic
}

/// Estetyczny podgląd okna aplikacji do kart wyboru w `ScreenCast`.
pub fn window_preview(accent: &str, width: i32, height: i32) -> gtk4::Picture {
    let (ar, ag, ab) = hex(accent);
    let pw = (width * 2).max(280);
    let ph = (height * 2).max(160);

    let tex = render_texture(pw, ph, |cr| {
        let sx = pw as f64 / 220.0;
        let sy = ph as f64 / 128.0;
        cr.scale(sx, sy);

        rounded_rect(cr, 0.0, 0.0, 220.0, 128.0, 11.0);
        cr.set_source_rgb(0.106, 0.114, 0.149);
        let _ = cr.fill();

        cr.save().ok();
        rounded_rect(cr, 0.0, 0.0, 220.0, 128.0, 11.0);
        cr.clip();
        cr.rectangle(0.0, 0.0, 58.0, 128.0);
        cr.set_source_rgb(0.137, 0.149, 0.192);
        let _ = cr.fill();
        cr.restore().ok();

        for (cx, h) in [(14.0, "#ff5f57"), (25.0, "#febc2e"), (36.0, "#28c840")] {
            let (r, g, b) = hex(h);
            cr.arc(cx, 14.0, 3.4, 0.0, std::f64::consts::TAU);
            cr.set_source_rgb(r, g, b);
            let _ = cr.fill();
        }

        rounded_rect(cr, 10.0, 32.0, 38.0, 7.0, 3.5);
        cr.set_source_rgba(ar, ag, ab, 0.58);
        let _ = cr.fill();
        for (y, w) in [(45.0, 32.0), (56.0, 35.0), (67.0, 28.0)] {
            rounded_rect(cr, 10.0, y, w, 5.0, 2.5);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.13);
            let _ = cr.fill();
        }

        rounded_rect(cr, 72.0, 20.0, 90.0, 8.0, 4.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.28);
        let _ = cr.fill();
        rounded_rect(cr, 72.0, 38.0, 132.0, 36.0, 7.0);
        cr.set_source_rgba(ar, ag, ab, 0.22);
        let _ = cr.fill();
        rounded_rect(cr, 72.0, 84.0, 132.0, 28.0, 7.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.06);
        let _ = cr.fill();

        rounded_rect(cr, 0.75, 0.75, 218.5, 126.5, 10.5);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.12);
        cr.set_line_width(1.2);
        let _ = cr.stroke();
    });

    let pic = gtk4::Picture::for_paintable(&tex);
    pic.set_size_request(width, height);
    pic.set_can_shrink(true);
    pic.set_halign(Align::Center);
    pic.set_valign(Align::Center);
    pic
}
