//! Okno wyboru ekranu i okna (ScreenCast / PipeWire) w stylu Calcite.

use {
    crate::gui::{
        PortalDispatcher, UiError, UiProxy,
        icons::{self, Glyph},
    },
    gtk4::{
        Align, Box as GtkBox, Button, FlowBox, Label, Orientation, PolicyType, ScrolledWindow,
        SelectionMode, Stack, StackTransitionType, Switch, ToggleButton, gdk,
        glib::{self, MainContext},
        prelude::*,
    },
    std::{cell::RefCell, process::Command, rc::Rc},
    tokio::sync::oneshot::Receiver as OneshotReceiver,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Monitor,
    Window,
}

#[derive(Debug, Clone)]
pub struct ScreenCastSource {
    pub id: String,
    pub kind: SourceKind,
    pub title: String,
    pub subtitle: String,
    pub icon_name: String,
}

pub struct ScreenCastUi {
    pub app_id: String,
    pub parent_window: String,
    pub activation_token: Option<String>,
    /// Bitmask zgodny ze specyfikacją xdg-desktop-portal: 1 = monitor, 2 = okno.
    pub source_types: u32,
    pub multiple: bool,
    pub allow_cursor_toggle: bool,
    pub allow_persist: bool,
}

#[derive(Debug, Clone)]
pub struct ScreenCastResult {
    pub selected: Vec<ScreenCastSource>,
    pub show_cursor: bool,
    pub persist: bool,
}

/// Zbiera dostępne monitory z GTK/GDK.
fn discover_monitors() -> Vec<ScreenCastSource> {
    let mut out = Vec::new();
    let Some(display) = gdk::Display::default() else {
        return out;
    };
    let monitors = display.monitors();
    for idx in 0..monitors.n_items() {
        let Some(obj) = monitors.item(idx) else {
            continue;
        };
        let Ok(mon) = obj.downcast::<gdk::Monitor>() else {
            continue;
        };
        let geo = mon.geometry();
        let hz = mon.refresh_rate();
        let subtitle = if hz > 0 {
            format!("{} × {} · {} Hz", geo.width(), geo.height(), (hz + 500) / 1000)
        } else {
            format!("{} × {}", geo.width(), geo.height())
        };
        let name = mon
            .connector()
            .map(|c| c.to_string())
            .or_else(|| mon.model().map(|m| m.to_string()))
            .unwrap_or_else(|| format!("Ekran {}", idx + 1));
        let title = if idx == 0 {
            "Ekran główny".to_owned()
        } else {
            format!("Ekran {}", idx + 1)
        };
        out.push(ScreenCastSource {
            id: name,
            kind: SourceKind::Monitor,
            title,
            subtitle,
            icon_name: "video-display-symbolic".to_owned(),
        });
    }
    out
}

/// Próbuje pobrać otwarte okna z dostępnych narzędzi (np. wmctrl).
fn discover_windows() -> Vec<ScreenCastSource> {
    if let Ok(output) = Command::new("wmctrl").arg("-lx").output()
        && output.status.success()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        let mut wins = Vec::new();
        for line in text.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 5 {
                continue;
            }
            let win_id = parts[0].to_owned();
            let class = parts[2].split('.').next_back().unwrap_or(parts[2]).to_owned();
            let title = parts[4..].join(" ");
            if title.is_empty() {
                continue;
            }
            wins.push(ScreenCastSource {
                id: win_id,
                kind: SourceKind::Window,
                title,
                subtitle: class,
                icon_name: "application-x-executable-symbolic".to_owned(),
            });
        }
        return wins;
    }
    Vec::new()
}

fn friendly_app_name(app_id: &str) -> String {
    if app_id.is_empty() {
        return "Aplikacja".to_owned();
    }
    let lower = app_id.to_ascii_lowercase();
    if lower.contains("obs") {
        return "OBS Studio".to_owned();
    }
    app_id
        .rsplit('.')
        .next()
        .unwrap_or(app_id)
        .to_owned()
}

fn build_source_card(
    src: &ScreenCastSource,
    index: usize,
    compact_three_col: bool,
    selected_ids: &Rc<RefCell<Vec<String>>>,
    multiple: bool,
    all_buttons: &Rc<RefCell<Vec<ToggleButton>>>,
    share_btn: &Button,
) -> ToggleButton {
    let btn = ToggleButton::new();
    btn.add_css_class("cl-sc-card");

    let (pw, ph) = if compact_three_col {
        (190, 108)
    } else {
        (278, 152)
    };

    let inner = GtkBox::new(Orientation::Vertical, 10);

    let preview = match src.kind {
        SourceKind::Monitor => icons::monitor_preview(index, pw, ph),
        SourceKind::Window => {
            let accent = match index % 3 {
                0 => "#55a6ff",
                1 => "#b58cff",
                _ => "#4fd08a",
            };
            icons::window_preview(accent, pw, ph)
        }
    };
    preview.set_halign(Align::Center);
    inner.append(&preview);

    let meta = GtkBox::new(Orientation::Horizontal, 9);
    meta.set_margin_start(2);
    meta.set_margin_end(2);
    meta.set_valign(Align::Center);
    let badge_tile = match src.kind {
        SourceKind::Monitor => {
            let color = match index % 3 {
                0 => "violet",
                1 => "blue",
                _ => "green",
            };
            icons::tile(Glyph::Display, color, 24)
        }
        SourceKind::Window => icons::tile(Glyph::Window, "blue", 24),
    };
    let text_col = GtkBox::new(Orientation::Vertical, 1);
    text_col.set_hexpand(true);
    text_col.set_valign(Align::Center);
    let title = Label::new(Some(&src.title));
    title.set_xalign(0.0);
    title.add_css_class("cl-name");
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    let sub = Label::new(Some(&src.subtitle));
    sub.set_xalign(0.0);
    sub.add_css_class("cl-dim");
    sub.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    text_col.append(&title);
    text_col.append(&sub);

    meta.append(&badge_tile);
    meta.append(&text_col);
    inner.append(&meta);
    btn.set_child(Some(&inner));

    let id = src.id.clone();
    let sel_ref = selected_ids.clone();
    let all_ref = all_buttons.clone();
    let share_ref = share_btn.clone();
    btn.connect_toggled(move |b| {
        if b.is_active() {
            if !multiple {
                for other in all_ref.borrow().iter() {
                    if other != b && other.is_active() {
                        other.set_active(false);
                    }
                }
                let mut sel = sel_ref.borrow_mut();
                sel.clear();
                sel.push(id.clone());
            } else {
                let mut sel = sel_ref.borrow_mut();
                if !sel.contains(&id) {
                    sel.push(id.clone());
                }
            }
        } else {
            sel_ref.borrow_mut().retain(|x| x != &id);
        }
        share_ref.set_sensitive(!sel_ref.borrow().is_empty());
    });

    all_buttons.borrow_mut().push(btn.clone());
    btn
}

impl ScreenCastUi {
    pub async fn run(self, proxy: &UiProxy) -> Result<ScreenCastResult, UiError> {
        crate::gui::run_ui_task(
            proxy,
            |send, context, close_on_close| self.run_impl(send, context, close_on_close),
            || UiError::Closed,
        )
        .await
    }

    fn run_impl(
        self,
        send: crate::gui::UiDispatcher<Result<ScreenCastResult, UiError>>,
        context: MainContext,
        close_on_close: OneshotReceiver<()>,
    ) {
        let dialog = crate::gui::dialog::CustomDialog::new("Udostępnianie ekranu", true);
        dialog.window.set_default_width(740);
        dialog.window.set_default_height(560);

        let hint = Label::new(Some("Esc anuluje · Enter udostępnia"));
        hint.add_css_class("cl-dim");
        hint.set_valign(Align::Center);
        dialog.footer.prepend(&hint);

        let cancel_btn = Button::with_label("Anuluj");
        cancel_btn.add_css_class("cl-btn");
        let share_btn = Button::with_label("Udostępnij");
        share_btn.add_css_class("cl-btn");
        share_btn.add_css_class("primary");
        share_btn.set_sensitive(false);

        dialog.action_area.append(&cancel_btn);
        dialog.action_area.append(&share_btn);

        let app_name = friendly_app_name(&self.app_id);

        // Nagłówek bezpośrednio na czystym tle okna (bez zewnętrznej karty!)
        let head = GtkBox::new(Orientation::Horizontal, 14);
        head.set_margin_bottom(2);
        head.append(&icons::tile(Glyph::Display, "violet", 48));

        let head_txt = GtkBox::new(Orientation::Vertical, 2);
        head_txt.set_valign(Align::Center);
        let title_lbl = Label::new(Some(&format!("{app_name} chce widzieć ekran")));
        title_lbl.set_xalign(0.0);
        title_lbl.add_css_class("cl-heading");
        let sub_lbl = Label::new(Some("Wybierz okno albo cały ekran do udostępnienia."));
        sub_lbl.set_xalign(0.0);
        sub_lbl.add_css_class("cl-body");
        head_txt.append(&title_lbl);
        head_txt.append(&sub_lbl);
        head.append(&head_txt);
        dialog.content_area.append(&head);

        let allow_monitors = (self.source_types & 1) != 0 || self.source_types == 0;
        let allow_windows = (self.source_types & 2) != 0 || self.source_types == 0;

        let monitors = if allow_monitors {
            discover_monitors()
        } else {
            Vec::new()
        };
        let windows = if allow_windows {
            discover_windows()
        } else {
            Vec::new()
        };

        // Przełącznik segmentowy Okna / Ekrany z jednoznacznym podświetleniem aktywnej zakładki
        let seg = GtkBox::new(Orientation::Horizontal, 3);
        seg.set_halign(Align::Start);
        seg.add_css_class("cl-seg");

        let tab_win = ToggleButton::with_label(&format!("Okna · {}", windows.len()));
        tab_win.add_css_class("cl-seg-btn");
        let tab_scr = ToggleButton::with_label(&format!("Ekrany · {}", monitors.len()));
        tab_scr.add_css_class("cl-seg-btn");
        tab_scr.set_group(Some(&tab_win));
        if allow_windows {
            seg.append(&tab_win);
        }
        if allow_monitors {
            seg.append(&tab_scr);
        }
        dialog.content_area.append(&seg);

        let stack = Stack::new();
        stack.set_transition_type(StackTransitionType::Crossfade);
        stack.set_transition_duration(120);
        stack.set_vexpand(true);

        let selected_ids: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let all_buttons: Rc<RefCell<Vec<ToggleButton>>> = Rc::new(RefCell::new(Vec::new()));

        let all_sources: Vec<ScreenCastSource> = windows
            .iter()
            .cloned()
            .chain(monitors.iter().cloned())
            .collect();

        // Zakładka Okna
        let win_cols = if windows.len() >= 3 { 3 } else { 2 };
        let win_flow = FlowBox::new();
        win_flow.set_selection_mode(SelectionMode::None);
        win_flow.set_max_children_per_line(win_cols);
        win_flow.set_min_children_per_line(win_cols);
        win_flow.set_column_spacing(12);
        win_flow.set_row_spacing(12);
        win_flow.set_homogeneous(true);
        win_flow.set_valign(Align::Start);

        let mut first_win_btn: Option<ToggleButton> = None;
        if windows.is_empty() {
            let empty = Label::new(Some(
                "Brak wykrytych okien — wybierz ekran w zakładce „Ekrany”.",
            ));
            empty.add_css_class("cl-body");
            empty.set_wrap(true);
            empty.set_margin_top(42);
            stack.add_named(&empty, Some("windows"));
        } else {
            for (idx, w) in windows.iter().enumerate() {
                let card = build_source_card(
                    w,
                    idx,
                    win_cols == 3,
                    &selected_ids,
                    self.multiple,
                    &all_buttons,
                    &share_btn,
                );
                if first_win_btn.is_none() {
                    first_win_btn = Some(card.clone());
                }
                win_flow.insert(&card, -1);
            }
            let scroll = ScrolledWindow::builder()
                .hscrollbar_policy(PolicyType::Never)
                .propagate_natural_height(true)
                .min_content_height(180)
                .child(&win_flow)
                .vexpand(true)
                .build();
            scroll.add_css_class("cl-clean-scroll");
            stack.add_named(&scroll, Some("windows"));
        }

        // Zakładka Ekrany (3 kolumny gdy są 3 monitory — nic nie jest ucięte!)
        let scr_cols = if monitors.len() >= 3 { 3 } else { 2 };
        let scr_flow = FlowBox::new();
        scr_flow.set_selection_mode(SelectionMode::None);
        scr_flow.set_max_children_per_line(scr_cols);
        scr_flow.set_min_children_per_line(scr_cols);
        scr_flow.set_column_spacing(12);
        scr_flow.set_row_spacing(12);
        scr_flow.set_homogeneous(true);
        scr_flow.set_valign(Align::Start);

        let mut first_scr_btn: Option<ToggleButton> = None;
        for (idx, m) in monitors.iter().enumerate() {
            let card = build_source_card(
                m,
                idx,
                scr_cols == 3,
                &selected_ids,
                self.multiple,
                &all_buttons,
                &share_btn,
            );
            if first_scr_btn.is_none() {
                first_scr_btn = Some(card.clone());
            }
            scr_flow.insert(&card, -1);
        }
        let scr_scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .propagate_natural_height(true)
            .min_content_height(180)
            .child(&scr_flow)
            .vexpand(true)
            .build();
        scr_scroll.add_css_class("cl-clean-scroll");
        stack.add_named(&scr_scroll, Some("screens"));

        if !windows.is_empty() && allow_windows {
            tab_win.set_active(true);
            stack.set_visible_child_name("windows");
            if let Some(btn) = first_win_btn {
                btn.set_active(true);
            }
        } else {
            tab_scr.set_active(true);
            stack.set_visible_child_name("screens");
            if let Some(btn) = first_scr_btn {
                btn.set_active(true);
            }
        }

        {
            let st = stack.clone();
            tab_win.connect_toggled(move |b| {
                if b.is_active() {
                    st.set_visible_child_name("windows");
                }
            });
        }
        {
            let st = stack.clone();
            tab_scr.connect_toggled(move |b| {
                if b.is_active() {
                    st.set_visible_child_name("screens");
                }
            });
        }

        dialog.content_area.append(&stack);

        // Jedna czysta karta opcji Calcite (.cl-group)
        let opts = GtkBox::new(Orientation::Vertical, 0);
        opts.add_css_class("cl-group");

        let cursor_switch = Switch::new();
        cursor_switch.set_active(true);
        cursor_switch.set_valign(Align::Center);
        let persist_switch = Switch::new();
        persist_switch.set_active(false);
        persist_switch.set_valign(Align::Center);

        let mut rows: Vec<GtkBox> = Vec::new();
        if self.allow_cursor_toggle {
            let row = GtkBox::new(Orientation::Horizontal, 12);
            row.add_css_class("cl-row");
            row.add_css_class("cl-slim");
            let lbl = Label::new(Some("Pokaż kursor myszy"));
            lbl.add_css_class("cl-name");
            lbl.set_hexpand(true);
            lbl.set_xalign(0.0);
            row.append(&lbl);
            row.append(&cursor_switch);
            rows.push(row);
        }
        if self.allow_persist {
            let row = GtkBox::new(Orientation::Horizontal, 12);
            row.add_css_class("cl-row");
            row.add_css_class("cl-slim");
            let lbl = Label::new(Some(&format!("Zapamiętaj wybór dla {app_name}")));
            lbl.add_css_class("cl-name");
            lbl.set_hexpand(true);
            lbl.set_xalign(0.0);
            row.append(&lbl);
            row.append(&persist_switch);
            rows.push(row);
        }
        if let Some(last) = rows.last() {
            last.add_css_class("last");
        }
        let has_opts = !rows.is_empty();
        for r in rows {
            opts.append(&r);
        }
        if has_opts {
            dialog.content_area.append(&opts);
        }

        let window = dialog.window.clone();
        window.set_default_widget(Some(&share_btn));

        let send_close = send.clone();
        window.connect_close_request(move |_| {
            let _ = send_close.dispatch(Err(UiError::Rejected));
            glib::Propagation::Proceed
        });

        let send_cancel = send.clone();
        cancel_btn.connect_clicked(glib::clone!(
            #[weak]
            window,
            move |_| {
                let _ = send_cancel.dispatch(Err(UiError::Rejected));
                window.close();
            }
        ));

        let send_ok = send.clone();
        let sel_ok = selected_ids.clone();
        share_btn.connect_clicked(glib::clone!(
            #[weak]
            window,
            #[weak]
            cursor_switch,
            #[weak]
            persist_switch,
            move |_| {
                let chosen = sel_ok.borrow();
                let selected: Vec<ScreenCastSource> = all_sources
                    .iter()
                    .filter(|s| chosen.contains(&s.id))
                    .cloned()
                    .collect();
                let res = if selected.is_empty() {
                    Err(UiError::Rejected)
                } else {
                    Ok(ScreenCastResult {
                        selected,
                        show_cursor: cursor_switch.is_active(),
                        persist: persist_switch.is_active(),
                    })
                };
                let _ = send_ok.dispatch(res);
                window.close();
            }
        ));

        crate::gui::windowing::external_window::setup_window(
            &window,
            &self.parent_window,
            self.activation_token.as_deref(),
        );

        window.show();
        context.spawn_local(async move {
            let _ = close_on_close.await;
            window.close();
        });
    }
}
