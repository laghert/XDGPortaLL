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
            accent_hex: "#0a84ff".to_owned(),
            icon_theme: "WhiteSur-dark".to_owned(),
            tint_alpha: 0.74,
            border_radius: 14,
        }
    }
}

fn preset_accent_hex(preset: &str) -> Option<&'static str> {
    match preset.to_ascii_lowercase().as_str() {
        "crystalblue" | "crystal_blue" | "blue" => Some("#0a84ff"),
        "indigo" => Some("#5e5ce6"),
        "purple" | "violet" => Some("#bf5af2"),
        "pink" => Some("#ff375f"),
        "red" | "crimson" => Some("#ff453a"),
        "orange" | "amber" => Some("#ff9f0a"),
        "green" | "mint" => Some("#30d158"),
        "teal" | "cyan" => Some("#64d2ff"),
        "graphite" | "slate" => Some("#8e8e93"),
        _ => None,
    }
}

fn read_crystal_theme_config() -> CrystalThemeConfig {
    let mut cfg = CrystalThemeConfig::default();
    let path = glib::user_config_dir().join("crystalde/config.toml");
    let Ok(contents) = fs::read_to_string(&path) else {
        return cfg;
    };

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
        let val = val.trim().trim_matches('"');
        match key {
            "color_scheme" => cfg.is_light = val.eq_ignore_ascii_case("light"),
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
    cfg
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
    let radius = cfg.border_radius;
    let card_radius = (radius - 2).max(8);
    let ctrl_radius = (radius - 6).max(6);
    let tint_a = cfg.tint_alpha;

    let (
        win_bg,
        header_bg,
        sidebar_bg,
        card_bg,
        popover_bg,
        entry_bg,
        border,
        border_subtle,
        highlight,
        fg,
        fg_muted,
        tile_bg,
        tile_hover,
        tile_active,
        sel_bg,
        sel_fg,
        sel_muted,
        win_shadow,
    ) = if cfg.is_light {
        (
            format!("rgba(244, 247, 252, {tint_a:.2})"),
            "rgba(255, 255, 255, 0.56)",
            "rgba(232, 237, 246, 0.62)",
            "rgba(255, 255, 255, 0.58)",
            "rgba(250, 252, 255, 0.94)",
            "rgba(255, 255, 255, 0.72)",
            "rgba(255, 255, 255, 0.76)",
            "rgba(15, 23, 42, 0.09)",
            "rgba(255, 255, 255, 0.92)",
            "rgba(17, 20, 28, 0.94)",
            "rgba(17, 20, 28, 0.62)",
            "rgba(15, 23, 42, 0.05)",
            "rgba(15, 23, 42, 0.095)",
            "rgba(15, 23, 42, 0.145)",
            format!("rgba({ar}, {ag}, {ab}, 0.22)"),
            "rgba(17, 20, 28, 0.96)",
            "rgba(17, 20, 28, 0.72)",
            "0 20px 54px rgba(15, 23, 42, 0.18)",
        )
    } else {
        (
            format!("rgba(20, 22, 29, {tint_a:.2})"),
            "rgba(255, 255, 255, 0.04)",
            "rgba(12, 14, 20, 0.54)",
            "rgba(255, 255, 255, 0.05)",
            "rgba(26, 29, 38, 0.94)",
            "rgba(0, 0, 0, 0.28)",
            "rgba(255, 255, 255, 0.18)",
            "rgba(255, 255, 255, 0.08)",
            "rgba(255, 255, 255, 0.22)",
            "rgba(246, 248, 252, 0.95)",
            "rgba(235, 240, 250, 0.62)",
            "rgba(255, 255, 255, 0.08)",
            "rgba(255, 255, 255, 0.14)",
            "rgba(255, 255, 255, 0.21)",
            format!("rgba({ar}, {ag}, {ab}, 0.30)"),
            "#ffffff",
            "rgba(255, 255, 255, 0.80)",
            "0 24px 64px rgba(0, 0, 0, 0.56)",
        )
    };

    format!(
        r#"
window.crystal-portal-dialog,
dialog.crystal-portal-dialog {{
    background: {win_bg};
    color: {fg};
    border-radius: {radius}px;
    border: 1px solid {border};
    box-shadow: inset 0 1px 0 {highlight}, {win_shadow};
    font-family: "Inter", "SF Pro Display", "SF Pro Text", sans-serif;
}}

window.crystal-portal-dialog headerbar,
window.crystal-portal-dialog headerbar.crystal-dialog-header,
dialog.crystal-portal-dialog headerbar {{
    background: {header_bg};
    color: {fg};
    border-bottom: 1px solid {border_subtle};
    box-shadow: inset 0 1px 0 {highlight};
    padding: 6px 14px;
    min-height: 46px;
}}

window.crystal-portal-dialog headerbar title {{
    font-weight: 600;
    font-size: 0.96em;
    letter-spacing: -0.015em;
}}

window.crystal-portal-dialog headerbar windowcontrols > button {{
    background: {tile_bg};
    border: 1px solid {border_subtle};
    border-radius: 999px;
    min-width: 24px;
    min-height: 24px;
    padding: 0;
    margin: 0 2px;
}}

window.crystal-portal-dialog headerbar windowcontrols > button:hover {{
    background: {tile_hover};
    border-color: {border};
}}

window.crystal-portal-dialog headerbar windowcontrols > button.close:hover {{
    background: rgba(255, 69, 58, 0.82);
    color: #ffffff;
}}

window.crystal-portal-dialog .crystal-dialog-card {{
    background: {card_bg};
    border: 1px solid {border_subtle};
    border-radius: {card_radius}px;
    box-shadow: inset 0 1px 0 {highlight};
    padding: 16px;
}}

window.crystal-portal-dialog .crystal-dialog-footer {{
    padding-top: 4px;
}}

window.crystal-portal-dialog .title-2 {{
    font-weight: 650;
    font-size: 1.08em;
    letter-spacing: -0.015em;
    color: {fg};
}}

window.crystal-portal-dialog .dim-label {{
    color: {fg_muted};
    font-size: 0.90em;
}}

window.crystal-portal-dialog scrolledwindow.crystal-glass-scroll,
window.crystal-portal-dialog frame > border {{
    background: transparent;
    border: 1px solid {border_subtle};
    border-radius: {card_radius}px;
}}

window.crystal-portal-dialog listbox.crystal-glass-list {{
    background: transparent;
    padding: 4px;
}}

window.crystal-portal-dialog listbox.crystal-glass-list > row {{
    border-radius: {ctrl_radius}px;
    margin: 2px 4px;
    padding: 8px 10px;
    color: {fg};
}}

window.crystal-portal-dialog listbox.crystal-glass-list > row:hover {{
    background: {tile_bg};
}}

window.crystal-portal-dialog listbox.crystal-glass-list > row:selected {{
    background: {sel_bg};
    color: {sel_fg};
    box-shadow: inset 0 0 0 1px rgba({ar}, {ag}, {ab}, 0.55);
}}

window.crystal-portal-dialog button {{
    background: {tile_bg};
    color: {fg};
    border: 1px solid {border_subtle};
    border-radius: 999px;
    padding: 6px 16px;
    min-height: 32px;
    font-weight: 550;
}}

window.crystal-portal-dialog button:hover {{
    background: {tile_hover};
    border-color: {border};
}}

window.crystal-portal-dialog button:active {{
    background: {tile_active};
}}

window.crystal-portal-dialog button.suggested-action {{
    background-image: linear-gradient(to bottom, rgba(255, 255, 255, 0.22), rgba(0, 0, 0, 0.08));
    background-color: {accent};
    color: #ffffff;
    border: 1px solid rgba(255, 255, 255, 0.26);
    box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.34), 0 2px 6px rgba({ar}, {ag}, {ab}, 0.35);
    font-weight: 600;
    padding: 6px 20px;
}}

window.crystal-portal-dialog button.suggested-action:hover {{
    background-color: shade({accent}, 1.08);
}}

window.crystal-portal-dialog button.suggested-action:disabled {{
    opacity: 0.45;
    box-shadow: none;
}}

window.crystal-portal-dialog entry,
window.crystal-portal-dialog searchentry {{
    background: {entry_bg};
    color: {fg};
    border: 1px solid {border_subtle};
    border-radius: {ctrl_radius}px;
    padding: 6px 12px;
    min-height: 32px;
}}

window.crystal-portal-dialog entry:focus-within,
window.crystal-portal-dialog searchentry:focus-within {{
    border-color: {accent};
    box-shadow: 0 0 0 3px rgba({ar}, {ag}, {ab}, 0.32);
}}

window.crystal-portal-dialog checkbutton {{
    color: {fg};
    padding: 3px 2px;
}}

window.crystal-portal-dialog checkbutton check,
window.crystal-portal-dialog checkbutton radio {{
    background: {entry_bg};
    border: 1px solid {border};
    border-radius: 5px;
    min-width: 18px;
    min-height: 18px;
}}

window.crystal-portal-dialog checkbutton radio {{
    border-radius: 999px;
}}

window.crystal-portal-dialog checkbutton:checked check,
window.crystal-portal-dialog checkbutton:checked radio {{
    background-color: {accent};
    border-color: {accent};
    color: #ffffff;
}}

window.crystal-portal-dialog popover > contents {{
    background: {popover_bg};
    color: {fg};
    border: 1px solid {border};
    border-radius: {card_radius}px;
    padding: 6px;
    box-shadow: 0 12px 34px rgba(0, 0, 0, 0.36);
}}

window.crystal-portal-dialog .linked > button {{
    border-radius: 0;
}}

window.crystal-portal-dialog .linked > button:first-child {{
    border-top-left-radius: 999px;
    border-bottom-left-radius: 999px;
}}

window.crystal-portal-dialog .linked > button:last-child {{
    border-top-right-radius: 999px;
    border-bottom-right-radius: 999px;
}}

window.crystal-portal-dialog scrollbar slider {{
    background: {tile_hover};
    border-radius: 999px;
    min-width: 5px;
    min-height: 5px;
}}

window.crystal-portal-dialog scrollbar slider:hover {{
    background: {tile_active};
}}

/* --- Finder Liquid Glass FileChooser --- */
window.macos-finder-window .finder-sidebar-pane {{
    background: {sidebar_bg};
    border-right: 1px solid {border_subtle};
}}

window.macos-finder-window .finder-sidebar-pane headerbar {{
    background: transparent;
    border-bottom: none;
    box-shadow: none;
    min-height: 40px;
    padding: 4px 10px;
}}

window.macos-finder-window .finder-sidebar-title {{
    font-size: 0.76em;
    font-weight: 700;
    letter-spacing: 0.07em;
    color: {fg_muted};
}}

window.macos-finder-window list.navigation-sidebar {{
    background: transparent;
    padding: 6px;
}}

window.macos-finder-window list.navigation-sidebar > row {{
    border-radius: {ctrl_radius}px;
    min-height: 32px;
    padding: 4px 10px;
    margin: 2px;
}}

window.macos-finder-window list.navigation-sidebar > row:hover {{
    background: {tile_bg};
}}

window.macos-finder-window list.navigation-sidebar > row:selected {{
    background: {sel_bg};
    color: {sel_fg};
    font-weight: 600;
    box-shadow: inset 0 0 0 1px rgba({ar}, {ag}, {ab}, 0.45);
}}

window.macos-finder-window list.navigation-sidebar > row:selected .finder-sidebar-icon {{
    color: {accent};
}}

window.macos-finder-window .finder-content-pane {{
    background: transparent;
}}

window.macos-finder-window listview.finder-file-list {{
    background: transparent;
    padding: 6px 4px;
}}

window.macos-finder-window listview.finder-file-list > row {{
    border-radius: {ctrl_radius}px;
    margin: 1px 8px;
    padding: 4px 10px;
    min-height: 34px;
}}

window.macos-finder-window listview.finder-file-list > row:hover {{
    background: {tile_bg};
}}

window.macos-finder-window listview.finder-file-list > row:selected {{
    background: {sel_bg};
    color: {sel_fg};
    box-shadow: inset 0 0 0 1px rgba({ar}, {ag}, {ab}, 0.50);
}}

window.macos-finder-window .finder-file-name {{
    font-weight: 550;
    font-size: 0.95em;
}}

window.macos-finder-window .finder-file-meta {{
    font-size: 0.84em;
    color: {fg_muted};
}}

window.macos-finder-window listview.finder-file-list > row:selected .finder-file-meta {{
    color: {sel_muted};
}}

window.macos-finder-window .finder-bottom-bar {{
    background: {header_bg};
    border-top: 1px solid {border_subtle};
    padding: 10px 16px;
}}

window.macos-finder-window .finder-save-label {{
    font-weight: 600;
    font-size: 0.92em;
    color: {fg_muted};
}}

window.macos-finder-window entry.finder-path-entry {{
    min-height: 30px;
    border-radius: 10px;
    padding: 0 10px;
    font-size: 13px;
    background: {header_bg};
    border: 1px solid {border_subtle};
}}

window.macos-finder-window entry.finder-path-entry:focus-within {{
    border-color: {accent};
}}

window.macos-finder-window .finder-ro-check {{
    font-size: 0.90em;
    color: {fg_muted};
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
