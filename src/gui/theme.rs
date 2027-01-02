//! Live reload of the user GTK stylesheet.
//!
//! GTK reads `~/.config/gtk-4.0/gtk.css` only when it starts, so a theme switch
//! leaves the portal's own dialogs on the previous palette until the service is
//! restarted. Mirror that file in a [`CssProvider`] and reload it when it
//! changes: the provider repaints the dialogs that are already open.

use {
    gtk4::{CssProvider, gdk::Display, gio, glib, prelude::*},
    std::{cell::RefCell, fs, mem, path::Path, rc::Rc, sync::OnceLock, time::Duration},
};

/// Sink for stylesheet contents, so the load/clear decision is testable
/// without constructing a real (display-bound) `CssProvider`.
trait CssTarget {
    fn set_from_path(&self, path: &Path);
    fn set_empty(&self);
}

impl CssTarget for CssProvider {
    fn set_from_path(&self, path: &Path) {
        self.load_from_path(path);
    }

    fn set_empty(&self) {
        self.load_from_data("");
    }
}

fn load_user_css(target: &impl CssTarget, path: &Path) {
    if path.is_file() {
        // Replace the CSS inside this provider: a v2 stylesheet goes into the
        // same slot at USER + 1, it does not create a second provider.
        target.set_from_path(path);
    } else {
        // Clear our mirror. GTK's own startup provider may still hold the old
        // stylesheet, so this does not fully retract its declarations.
        target.set_empty();
    }
}

/// Does this monitor event concern the user stylesheet? Both sides of a move
/// are checked, since GIO reports the destination in `other_file` on some
/// backends and atomic theme switches rely on that event.
fn is_css_event(file: &gio::File, other_file: Option<&gio::File>) -> bool {
    let is_css = |f: &gio::File| {
        f.basename()
            .is_some_and(|name| name == Path::new("gtk.css"))
    };
    is_css(file) || other_file.is_some_and(is_css)
}

struct CrystalThemeConfig {
    is_light: bool,
    accent_hex: String,
    icon_theme: String,
    tint_alpha: f32,
    border_radius: i32,
}

impl Default for CrystalThemeConfig {
    fn default() -> Self {
        Self {
            is_light: false,
            accent_hex: "#3584e4".to_owned(),
            icon_theme: "WhiteSur-dark".to_owned(),
            tint_alpha: 1.0,
            border_radius: 18,
        }
    }
}

fn preset_accent_hex(preset: &str) -> Option<&'static str> {
    match preset.to_ascii_lowercase().as_str() {
        "crystalblue" | "crystal_blue" | "blue" => Some("#3584e4"),
        "indigo" => Some("#5e5ce6"),
        "purple" | "violet" => Some("#7a48d8"),
        "pink" => Some("#ff375f"),
        "red" | "crimson" => Some("#ff453a"),
        "orange" | "amber" => Some("#ea7317"),
        "green" | "mint" => Some("#1f9d5c"),
        "teal" | "cyan" => Some("#3aa3d8"),
        "graphite" | "slate" => Some("#656a7a"),
        _ => None,
    }
}

fn read_crystal_theme_config() -> CrystalThemeConfig {
    let mut cfg = CrystalThemeConfig::default();
    let path = glib::user_config_dir().join("crystalde/config.toml");
    if let Ok(contents) = fs::read_to_string(&path) {
        let mut custom_accent: Option<String> = None;
        let mut preset_accent: Option<&'static str> = None;

        for raw in contents.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
                continue;
            }
            let Some((key, val)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let val = val.split_once(" #").map_or(val, |(v, _)| v);
            let val = val.trim().trim_matches(['"', '\'']);
            match key {
                "color_scheme" | "gtk_theme" => {
                    cfg.is_light = val.to_ascii_lowercase().contains("light");
                }
                "icon_theme" if !val.is_empty() => cfg.icon_theme = val.to_owned(),
                "accent" => preset_accent = preset_accent_hex(val),
                "custom_accent_hex" if val.starts_with('#') && (val.len() == 7 || val.len() == 4) => {
                    custom_accent = Some(val.to_owned());
                }
                "tint_alpha" => {
                    if let Ok(a) = val.parse::<f32>() {
                        cfg.tint_alpha = (a * 0.84).clamp(0.56, 0.88);
                    }
                }
                "border_radius" => {
                    if let Ok(r) = val.parse::<i32>() {
                        cfg.border_radius = r.clamp(10, 24);
                    }
                }
                _ => {}
            }
        }
        if let Some(hex) = custom_accent.or_else(|| preset_accent.map(str::to_owned)) {
            cfg.accent_hex = hex;
        }
    }

    // Tak jak w CrystalDE/crates/calcite/src/theme.rs: zmienne środowiskowe mają pierwszeństwo.
    match std::env::var("CALCITE_THEME").as_deref() {
        Ok("light") => cfg.is_light = true,
        Ok("dark") => cfg.is_light = false,
        _ => {}
    }
    if let Ok(val) = std::env::var("CALCITE_ACCENT") {
        let v = val.trim();
        if let Some(hex) = preset_accent_hex(v) {
            cfg.accent_hex = hex.to_owned();
        } else if v.starts_with('#') && v.len() == 7 && v[1..].bytes().all(|b| b.is_ascii_hexdigit())
        {
            cfg.accent_hex = v.to_ascii_lowercase();
        }
    }
    cfg
}

/// Czy aktywny motyw Calcite jest jasny (do doboru koloru ikon paska narzędzi).
pub fn is_light_theme() -> bool {
    read_crystal_theme_config().is_light
}

/// Kolor akcentu wybrany w Ustawieniach.
pub fn accent_hex() -> String {
    read_crystal_theme_config().accent_hex
}

fn hex_to_rgb(hex: &str) -> (u8, u8, u8) {
    let h = hex.trim_start_matches('#');
    if h.len() == 6
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&h[0..2], 16),
            u8::from_str_radix(&h[2..4], 16),
            u8::from_str_radix(&h[4..6], 16),
        )
    {
        return (r, g, b);
    }
    (10, 132, 255)
}

fn build_crystal_glass_css(cfg: &CrystalThemeConfig) -> String {
    let (ar, ag, ab) = hex_to_rgb(&cfg.accent_hex);
    let accent = &cfg.accent_hex;
    let dark = !cfg.is_light;

    // Dokładne tokeny 1:1 z CrystalDE/crates/calcite/src/theme.rs
    let (bg, side, card, card_elev, pop, fg, dim, ink, win_shadow, sel_muted) = if dark {
        (
            "#17181d",
            "#1f2027",
            "#22242c",
            "#2c2f3a",
            "#262831",
            "#f4f4f7",
            "#9a9dab",
            "255,255,255",
            "0 30px 70px rgba(0, 0, 0, 0.55), 0 0 0 1px rgba(255, 255, 255, 0.09)",
            "rgba(244, 244, 247, 0.78)",
        )
    } else {
        (
            "#f5f5f8",
            "#e9eaf0",
            "#ffffff",
            "#ffffff",
            "#ffffff",
            "#16181f",
            "#5d6271",
            "20,23,31",
            "0 24px 60px rgba(20, 23, 40, 0.20), 0 0 0 1px rgba(20, 23, 31, 0.10)",
            "#464b59",
        )
    };

    let line = format!("rgba({ink},{})", if dark { "0.075" } else { "0.08" });
    let hover = format!("rgba({ink},0.07)");
    let fill = format!("rgba({ink},{})", if dark { "0.09" } else { "0.07" });
    let selected = format!("rgba({ink},0.12)");
    let soft = format!("rgba({ar},{ag},{ab},0.20)");
    let entry_bg = if dark {
        "rgba(0, 0, 0, 0.26)"
    } else {
        "rgba(255, 255, 255, 0.96)"
    };
    let line_hi = format!("rgba({ink},{})", if dark { "0.14" } else { "0.14" });

    format!(
        r#"
@define-color cl_accent {accent};
@define-color accent_color {accent};
@define-color accent_bg_color {accent};
@define-color theme_bg_color {pop};
@define-color theme_fg_color {fg};
@define-color theme_base_color {card};
@define-color theme_text_color {fg};
@define-color theme_selected_bg_color {accent};
@define-color theme_selected_fg_color #ffffff;

/* --- Styl Calcite 1:1 (CrystalDE/crates/calcite/src/theme.rs) --- */
window.cl-window,
window.crystal-portal-dialog,
dialog.crystal-portal-dialog {{
    background: {bg};
    color: {fg};
    font-family: "Inter", "SF Pro Text", system-ui, sans-serif;
    font-size: 13px;
}}

window.cl-window.csd,
window.crystal-portal-dialog.csd {{
    border-radius: 18px;
    box-shadow: {win_shadow};
}}

window.cl-window.csd.maximized,
window.cl-window.csd.fullscreen,
window.cl-window.csd.tiled {{
    border-radius: 0;
}}

.cl-toolbar {{
    min-height: 40px;
    padding: 8px 16px 0 16px;
    background: transparent;
}}

.cl-sidebar {{
    background: {side};
    border: 1px solid {line};
    border-radius: 14px;
    padding: 10px 8px 8px 8px;
}}

/* Światła macOS (czerwony, żółty, zielony) — dokładnie 12×12 px */
window.cl-window .cl-lights,
window.crystal-portal-dialog .cl-lights {{
    padding-left: 4px;
}}
window.cl-window button.cl-light,
window.crystal-portal-dialog button.cl-light {{
    min-width: 12px;
    min-height: 12px;
    padding: 0;
    margin: 0;
    border: none;
    border-radius: 999px;
    box-shadow: inset 0 0 0 0.5px rgba(0, 0, 0, 0.22);
}}
window.cl-window button.cl-light.cl-close {{ background: #ff5f57; }}
window.cl-window button.cl-light.cl-min {{ background: #febc2e; }}
window.cl-window button.cl-light.cl-max {{ background: #28c840; }}
window.cl-window button.cl-light:hover {{ filter: brightness(0.90); }}

/* Typografia skali Calcite: 11/12/13/15/20/28 */
.cl-title {{ font-size: 28px; font-weight: 800; letter-spacing: -0.02em; color: {fg}; }}
.cl-heading,
window.crystal-portal-dialog .title-2 {{
    font-size: 20px;
    font-weight: 700;
    letter-spacing: -0.02em;
    color: {fg};
}}
.cl-section {{ font-size: 15px; font-weight: 700; color: {fg}; }}
.cl-name {{ font-size: 13px; font-weight: 600; color: {fg}; }}
.cl-body {{ font-size: 13px; color: {dim}; }}
.cl-dim,
window.crystal-portal-dialog .dim-label {{
    font-size: 12px;
    color: {dim};
}}
.cl-small {{ font-size: 11px; color: {dim}; }}
.cl-caps {{
    font-size: 11px;
    font-weight: 700;
    color: {dim};
    padding: 10px 8px 4px 8px;
}}

/* Kafelki ikon (promień 30%, gradient 1:1 z Calcite) */
.cl-tile {{
    border-radius: 30%;
    color: #ffffff;
    box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.25);
}}
.cl-blue {{ background-image: linear-gradient(to bottom, #55a6ff, #2a72e5); }}
.cl-green {{ background-image: linear-gradient(to bottom, #4fd08a, #1f9d5c); }}
.cl-orange {{ background-image: linear-gradient(to bottom, #ffb04d, #ea7317); }}
.cl-violet {{ background-image: linear-gradient(to bottom, #b58cff, #7a48d8); }}
.cl-gray {{ background-image: linear-gradient(to bottom, #9da1b0, #656a7a); }}

/* Grupy i wiersze (jedyna ramka w oknie — bez karty-w-karcie!) */
.cl-group {{
    background: {card};
    border: 1px solid {line};
    border-radius: 14px;
    padding: 0;
}}
.cl-row {{
    min-height: 52px;
    padding: 8px 14px;
    border-bottom: 1px solid {line};
}}
.cl-row.last {{
    border-bottom: none;
}}
.cl-row.cl-slim {{
    min-height: 44px;
    padding: 6px 14px;
}}

/* Stopka z pełną linią */
.cl-footer,
window.crystal-portal-dialog .crystal-dialog-footer {{
    border-top: 1px solid {line};
    padding: 13px 20px;
    background: {bg};
}}

/* Przyciski Calcite (czysta specyficzność — bez :not(...), żeby .primary zawsze wygrywało!) */
window.cl-window button.cl-btn {{
    min-height: 34px;
    min-width: 32px;
    padding: 0 18px;
    border: none;
    border-radius: 10px;
    box-shadow: none;
    background: {fill};
    color: {fg};
    font-weight: 600;
    font-size: 13px;
}}
window.cl-window button.cl-btn:hover {{
    background: rgba({ink}, 0.16);
}}
window.cl-window button.cl-btn:disabled {{
    color: {dim};
}}
window.cl-window button.cl-btn.primary,
window.cl-window button.suggested-action {{
    background-image: linear-gradient(to bottom, shade({accent}, 1.12), {accent});
    color: #ffffff;
    border: none;
    border-radius: 10px;
    min-height: 34px;
    padding: 0 18px;
    box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.22), 0 2px 8px rgba({ar}, {ag}, {ab}, 0.35);
    font-weight: 600;
    font-size: 13px;
}}
window.cl-window button.cl-btn.primary:hover,
window.cl-window button.suggested-action:hover {{
    background-image: linear-gradient(to bottom, shade({accent}, 1.20), shade({accent}, 1.06));
}}
window.cl-window button.cl-btn.primary:disabled,
window.cl-window button.suggested-action:disabled {{
    background-image: none;
    background: rgba({ar}, {ag}, {ab}, 0.32);
    color: rgba(255, 255, 255, 0.68);
    box-shadow: none;
}}

/* Dropdown (np. filtr typów plików w FileChooser) */
window.cl-window dropdown > button {{
    min-height: 32px;
    border-radius: 10px;
    background: {fill};
    border: none;
    color: {fg};
    padding: 0 12px;
    box-shadow: none;
    font-weight: 500;
}}
window.cl-window dropdown > button:hover {{
    background: rgba({ink}, 0.14);
}}

/* Przezroczyste przyciski ikon w pasku narzędzi (1:1 z Calcite .cl-icon) */
window.cl-window button.cl-icon {{
    min-width: 32px;
    min-height: 32px;
    padding: 0;
    border: none;
    border-radius: 10px;
    box-shadow: none;
    background: transparent;
    color: {fg};
}}
window.cl-window button.cl-icon:hover {{
    background: {hover};
}}
window.cl-window button.cl-icon:checked {{
    background: {selected};
}}
window.cl-window button.cl-icon:disabled {{
    opacity: 0.35;
}}

/* Przełącznik segmentowy (Okna / Ekrany) — jednoznacznie podświetlona aktywna zakładka */
.cl-seg {{
    background: {fill};
    border-radius: 10px;
    padding: 3px;
}}
window.cl-window button.cl-seg-btn {{
    background: transparent;
    color: {dim};
    border: none;
    border-radius: 8px;
    box-shadow: none;
    min-height: 28px;
    padding: 0 14px;
    font-size: 12.5px;
    font-weight: 600;
}}
window.cl-window button.cl-seg-btn:hover {{
    color: {fg};
}}
window.cl-window button.cl-seg-btn:checked {{
    background: {card_elev};
    color: {fg};
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.26), 0 0 0 1px {line};
}}

/* Karty wyboru ekranu / okna (ScreenCast) */
window.cl-window button.cl-sc-card {{
    background: {card};
    border: 1.5px solid {line};
    border-radius: 14px;
    padding: 9px;
    box-shadow: none;
    color: {fg};
}}
window.cl-window button.cl-sc-card:hover {{
    background: {card_elev};
    border-color: {line_hi};
}}
window.cl-window button.cl-sc-card:checked {{
    background: {soft};
    border-color: {accent};
    box-shadow: 0 0 0 2px rgba({ar}, {ag}, {ab}, 0.22);
}}

/* Przełączniki macOS (1:1 z Calcite) */
window.cl-window switch {{
    background: {fill};
    border: none;
    box-shadow: none;
    border-radius: 999px;
    min-width: 38px;
    min-height: 22px;
    padding: 2px;
}}
window.cl-window switch:checked {{
    background: {accent};
}}
window.cl-window switch > slider {{
    min-width: 18px;
    min-height: 18px;
    margin: 0;
    border: none;
    border-radius: 999px;
    background: #ffffff;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.30);
}}
window.cl-window switch > image {{
    color: transparent;
}}

/* Pola tekstowe */
window.cl-window entry,
window.cl-window searchentry,
.cl-field {{
    background: {entry_bg};
    color: {fg};
    border: 1px solid {line_hi};
    border-radius: 10px;
    padding: 0 12px;
    min-height: 34px;
    box-shadow: none;
}}
window.cl-window entry:focus-within,
window.cl-window searchentry:focus-within,
.cl-field:focus-within {{
    border-color: {accent};
    box-shadow: 0 0 0 3px rgba({ar}, {ag}, {ab}, 0.20);
}}

/* Przewijanie i listy wewnątrz .cl-group */
window.cl-window scrolledwindow.cl-clean-scroll,
window.cl-window scrolledwindow.cl-clean-scroll viewport,
window.cl-window scrolledwindow.crystal-glass-scroll,
window.cl-window scrolledwindow.crystal-glass-scroll viewport,
window.cl-window frame > border {{
    background: transparent;
    border: none;
}}

window.cl-window listbox.cl-list,
window.cl-window listbox.crystal-glass-list {{
    background: transparent;
    padding: 0;
}}
window.cl-window listbox.cl-list > row,
window.cl-window listbox.crystal-glass-list > row {{
    min-height: 52px;
    padding: 6px 14px;
    border-bottom: 1px solid {line};
    border-radius: 0;
    margin: 0;
    color: {fg};
}}
window.cl-window listbox.cl-list > row:last-child,
window.cl-window listbox.crystal-glass-list > row:last-child {{
    border-bottom: none;
}}
window.cl-window listbox.cl-list > row:hover,
window.cl-window listbox.crystal-glass-list > row:hover {{
    background: {hover};
}}
window.cl-window listbox.cl-list > row:selected,
window.cl-window listbox.crystal-glass-list > row:selected {{
    background: {soft};
    color: {fg};
    box-shadow: none;
}}

/* Checkboxy i radia */
window.cl-window checkbutton {{
    color: {fg};
    padding: 2px 0;
}}
window.cl-window checkbutton check,
window.cl-window checkbutton radio {{
    background: {entry_bg};
    border: 1px solid {line_hi};
    border-radius: 5px;
    min-width: 14px;
    min-height: 14px;
    padding: 1px;
    margin-right: 6px;
}}
window.cl-window checkbutton radio {{
    border-radius: 999px;
}}
window.cl-window checkbutton:checked check,
window.cl-window checkbutton:checked radio {{
    background-color: {accent};
    border-color: {accent};
    color: #ffffff;
}}

/* Panel boczny FileChooser: ikony kreską, bez kafelków */
window.cl-window .fc-caps {{
    font-size: 11px;
    font-weight: 700;
    color: {dim};
    padding: 12px 10px 4px 10px;
}}
window.cl-window .fc-place-row {{
    border-radius: 8px;
}}
window.cl-window .fc-place-row:hover {{
    background: {hover};
}}
window.cl-window .fc-place-row.active {{
    background: {selected};
}}
window.cl-window .fc-place-row.unmounted {{
    opacity: 0.55;
}}
window.cl-window button.fc-place,
window.cl-window button.fc-eject {{
    min-height: 30px;
    padding: 0 10px;
    border: none;
    border-radius: 8px;
    background: transparent;
    box-shadow: none;
    color: {fg};
    font-weight: 500;
}}
window.cl-window .fc-place-row.active button.fc-place {{
    font-weight: 600;
}}
window.cl-window .fc-place-row.with-usage button.fc-place {{
    padding: 4px 10px 1px 10px;
}}
window.cl-window button.fc-eject {{
    min-width: 26px;
    min-height: 26px;
    padding: 0;
    margin-right: 3px;
}}
window.cl-window button.fc-eject:hover {{
    background: {fill};
}}
window.cl-window levelbar.fc-usage trough {{
    min-height: 3px;
    padding: 0;
    border: none;
    border-radius: 999px;
    background: {fill};
}}
window.cl-window levelbar.fc-usage block {{
    min-height: 3px;
    border: none;
    border-radius: 999px;
}}
window.cl-window levelbar.fc-usage block.filled {{
    background: {accent};
}}
window.cl-window levelbar.fc-usage block.empty {{
    background: transparent;
}}

/* Okruszki ścieżki */
window.cl-window .fc-crumbs {{
    background: {hover};
    border-radius: 10px;
    padding: 2px 4px;
}}
window.cl-window button.fc-crumb {{
    min-height: 28px;
    min-width: 0;
    padding: 0 6px;
    border: none;
    border-radius: 7px;
    background: transparent;
    box-shadow: none;
    color: {dim};
    font-size: 12.5px;
    font-weight: 500;
}}
window.cl-window button.fc-crumb:hover {{
    background: {fill};
    color: {fg};
}}
window.cl-window button.fc-crumb.current {{
    color: {fg};
    font-weight: 600;
}}

/* Nagłówki kolumn */
window.cl-window .fc-columns {{
    border-bottom: 1px solid {line};
    padding: 0 24px 2px 24px;
}}
window.cl-window button.fc-column {{
    min-height: 24px;
    min-width: 0;
    padding: 0 6px;
    border: none;
    border-radius: 6px;
    background: transparent;
    box-shadow: none;
    color: {dim};
    font-size: 11px;
    font-weight: 700;
}}
window.cl-window button.fc-column:hover {{
    background: {hover};
}}
window.cl-window button.fc-column.current {{
    color: {fg};
}}

/* Siatka */
window.cl-window gridview.fc-grid {{
    background: transparent;
    padding: 10px 12px;
}}
window.cl-window gridview.fc-grid > child {{
    border-radius: 12px;
    padding: 10px 4px;
    margin: 2px;
}}
window.cl-window gridview.fc-grid > child:hover {{
    background: {hover};
}}
window.cl-window gridview.fc-grid > child:selected {{
    background: {soft};
}}
window.cl-window .fc-grid-name {{
    font-size: 12px;
    color: {fg};
}}

/* Podgląd, pasek stanu i menu */
window.cl-window .fc-preview {{
    border-left: 1px solid {line};
    padding: 18px 14px;
}}
window.cl-window .fc-status {{
    font-size: 11px;
    color: {dim};
    padding: 4px 20px 6px 20px;
}}
window.cl-window .fc-empty {{
    color: {dim};
}}
window.cl-window button.fc-menu-item {{
    min-height: 30px;
    padding: 0 12px;
    border: none;
    border-radius: 8px;
    background: transparent;
    box-shadow: none;
    color: {fg};
    font-weight: 500;
}}
window.cl-window button.fc-menu-item:hover {{
    background: {accent};
    color: #ffffff;
}}

/* Lista plików FileChooser */
window.cl-window listview.finder-file-list {{
    background: transparent;
    padding: 4px 8px;
}}
window.cl-window listview.finder-file-list > row {{
    border-radius: 10px;
    margin: 1px 6px;
    padding: 5px 10px;
    min-height: 38px;
}}
window.cl-window listview.finder-file-list > row:hover {{
    background: {hover};
}}
window.cl-window listview.finder-file-list > row:selected {{
    background: {soft};
    color: {fg};
}}
window.cl-window .finder-file-name {{
    font-weight: 550;
    font-size: 13px;
    color: {fg};
}}
window.cl-window .finder-file-meta {{
    font-size: 12px;
    color: {dim};
}}
window.cl-window listview.finder-file-list > row:selected .finder-file-meta {{
    color: {sel_muted};
}}

/* Pole ścieżki */
window.cl-window entry.finder-path-entry {{
    min-height: 32px;
    border-radius: 10px;
    padding: 0 10px;
    font-size: 12.5px;
}}

window.cl-window .finder-save-label {{
    font-size: 12.5px;
    font-weight: 600;
    color: {dim};
}}
window.cl-window .finder-ro-check {{
    font-size: 12px;
    color: {dim};
}}

window.cl-window popover > contents {{
    background: {pop};
    color: {fg};
    border: 1px solid {line};
    border-radius: 14px;
    padding: 8px;
    box-shadow: 0 8px 20px rgba(0, 0, 0, 0.35);
}}

window.cl-window scrollbar {{
    background: transparent;
    border: none;
}}
window.cl-window scrollbar slider {{
    background: {fill};
    border-radius: 999px;
    min-width: 5px;
    min-height: 5px;
}}
"#
    )
}

thread_local! {
    static GLASS_PROVIDER: RefCell<Option<CssProvider>> = const { RefCell::new(None) };
}

/// Apply CrystalDE's Liquid Glass CSS theme to all XDGPortaLL dialogs (idempotent & live-reloadable).
pub fn apply_crystal_glass_theme() {
    let cfg = read_crystal_theme_config();
    if let Some(settings) = gtk4::Settings::default() {
        settings.set_gtk_icon_theme_name(Some(&cfg.icon_theme));
    }
    let style_mgr = libadwaita::StyleManager::default();
    style_mgr.set_color_scheme(if cfg.is_light {
        libadwaita::ColorScheme::ForceLight
    } else {
        libadwaita::ColorScheme::ForceDark
    });

    let Some(display) = Display::default() else {
        tracing::debug!("No default display; CrystalDE Glass theme skipped");
        return;
    };

    let css = build_crystal_glass_css(&cfg);
    GLASS_PROVIDER.with(|slot| {
        let mut guard = slot.borrow_mut();
        let provider = guard.get_or_insert_with(|| {
            let p = CssProvider::new();
            p.connect_parsing_error(|_, _, err| {
                tracing::warn!(%err, "CrystalDE Glass CSS parse error");
            });
            gtk4::style_context_add_provider_for_display(
                &display,
                &p,
                gtk4::STYLE_PROVIDER_PRIORITY_USER,
            );
            p
        });
        provider.load_from_data(&css);
    });
}

/// Mirror `~/.config/gtk-4.0/gtk.css` in a display-level provider that follows
/// rewrites and symlink swaps, so open dialogs repaint on a theme switch.
pub fn watch_user_theme() {
    // Installing a second provider would mask the first and leak its monitor.
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }

    let Some(display) = Display::default() else {
        tracing::debug!("No default display; live user CSS reload is disabled");
        return;
    };

    let dir = glib::user_config_dir().join("gtk-4.0");
    if let Err(err) = fs::create_dir_all(&dir) {
        tracing::debug!(path = %dir.display(), %err, "Could not create gtk-4.0 config directory");
        return;
    }

    let css = dir.join("gtk.css");
    let provider = CssProvider::new();
    provider.connect_parsing_error(|_, _, err| {
        tracing::warn!(%err, "Invalid user gtk.css");
    });

    load_user_css(&provider, &css);
    // GTK loads gtk.css at startup into its own provider at USER (800) and
    // never reloads it — that layer is frozen with the startup stylesheet.
    // Register one provider one step above it, so our current CSS wins where
    // both declare a property. This happens once; reloading replaces this
    // provider's contents rather than adding another provider at USER + 1.
    gtk4::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_USER + 1,
    );

    let Ok(monitor) = gio::File::for_path(&dir)
        .monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
    else {
        tracing::debug!(path = %dir.display(), "Could not monitor gtk-4.0 for CSS changes");
        return;
    };
    monitor.set_rate_limit(100);

    // A single rewrite produces several events; coalesce them into one reload
    // instead of parsing a partially written stylesheet on the main thread.
    let pending = Rc::new(RefCell::new(None::<glib::SourceId>));
    monitor.connect_changed({
        let provider = provider.clone();
        let css = css.clone();
        let pending = pending.clone();
        move |_, file, other_file, _| {
            if !is_css_event(file, other_file) {
                return;
            }
            if let Some(id) = pending.borrow_mut().take() {
                id.remove();
            }
            let id = glib::timeout_add_local_once(Duration::from_millis(50), {
                let provider = provider.clone();
                let css = css.clone();
                let pending = pending.clone();
                move || {
                    *pending.borrow_mut() = None;
                    load_user_css(&provider, &css);
                }
            });
            *pending.borrow_mut() = Some(id);
        }
    });
    // Keep the monitor (and its callback) alive for the daemon's lifetime.
    mem::forget(monitor);

    let crystal_dir = glib::user_config_dir().join("crystalde");
    if let Ok(cmon) = gio::File::for_path(&crystal_dir)
        .monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
    {
        cmon.set_rate_limit(150);
        let cpending = Rc::new(RefCell::new(None::<glib::SourceId>));
        cmon.connect_changed(move |_, file, other_file, _| {
            let is_cfg = |f: &gio::File| {
                f.basename()
                    .is_some_and(|name| name == Path::new("config.toml"))
            };
            if !(is_cfg(file) || other_file.is_some_and(is_cfg)) {
                return;
            }
            if let Some(id) = cpending.borrow_mut().take() {
                id.remove();
            }
            let p_c = cpending.clone();
            let id = glib::timeout_add_local_once(Duration::from_millis(80), move || {
                *p_c.borrow_mut() = None;
                apply_crystal_glass_theme();
            });
            *cpending.borrow_mut() = Some(id);
        });
        mem::forget(cmon);
    }
}

#[cfg(test)]
mod tests {
    use {super::*, std::path::PathBuf};

    #[derive(Debug, PartialEq)]
    enum Loaded {
        Path(PathBuf),
        Empty,
    }

    #[derive(Default)]
    struct Recorder(RefCell<Vec<Loaded>>);

    impl CssTarget for Recorder {
        fn set_from_path(&self, path: &Path) {
            self.0.borrow_mut().push(Loaded::Path(path.to_path_buf()));
        }

        fn set_empty(&self) {
            self.0.borrow_mut().push(Loaded::Empty);
        }
    }

    fn config_file(name: &str) -> gio::File {
        gio::File::for_path(Path::new("/config/gtk-4.0").join(name))
    }

    #[test]
    fn a_stylesheet_event_is_recognized() {
        assert!(is_css_event(&config_file("gtk.css"), None));
    }

    #[test]
    fn the_destination_of_a_move_is_recognized() {
        assert!(is_css_event(
            &config_file("gtk.css.new"),
            Some(&config_file("gtk.css"))
        ));
    }

    #[test]
    fn unrelated_config_files_are_ignored() {
        assert!(!is_css_event(&config_file("settings.ini"), None));
        assert!(!is_css_event(&config_file("gtk.css~"), None));
        assert!(!is_css_event(&config_file("assets"), None));
        assert!(!is_css_event(
            &config_file("gtk.css.new"),
            Some(&config_file("gtk.css~"))
        ));
    }

    #[test]
    fn an_existing_stylesheet_is_loaded_from_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let css = dir.path().join("gtk.css");
        fs::write(&css, "button {}").unwrap();
        let recorder = Recorder::default();
        load_user_css(&recorder, &css);
        assert_eq!(recorder.0.borrow().as_slice(), &[Loaded::Path(css)]);
    }

    #[test]
    fn a_missing_stylesheet_clears_the_mirror() {
        let dir = tempfile::tempdir().unwrap();
        let css = dir.path().join("gtk.css");
        let recorder = Recorder::default();
        load_user_css(&recorder, &css);
        assert_eq!(recorder.0.borrow().as_slice(), &[Loaded::Empty]);
    }

    #[test]
    fn a_directory_named_gtk_css_does_not_load_as_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let css = dir.path().join("gtk.css");
        fs::create_dir(&css).unwrap();
        let recorder = Recorder::default();
        load_user_css(&recorder, &css);
        assert_eq!(recorder.0.borrow().as_slice(), &[Loaded::Empty]);
    }
}
