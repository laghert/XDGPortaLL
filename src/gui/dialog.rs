use gtk4::{Align, Box as GtkBox, Button, Justification, Label, Orientation, Window, WindowHandle, glib, prelude::*};

/// Zestaw trzech świateł macOS (czerwony, żółty, zielony) po lewej stronie paska tytułu.
pub fn traffic_lights(window: &Window) -> GtkBox {
    let box_ = GtkBox::new(Orientation::Horizontal, 8);
    box_.set_valign(Align::Center);
    box_.add_css_class("cl-lights");

    let close = Button::new();
    close.set_size_request(12, 12);
    close.set_valign(Align::Center);
    close.set_halign(Align::Center);
    close.add_css_class("cl-light");
    close.add_css_class("cl-close");
    close.set_tooltip_text(Some("Zamknij"));
    close.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| {
            window.close();
        }
    ));

    let min = Button::new();
    min.set_size_request(12, 12);
    min.set_valign(Align::Center);
    min.set_halign(Align::Center);
    min.add_css_class("cl-light");
    min.add_css_class("cl-min");
    min.set_tooltip_text(Some("Zminimalizuj"));
    min.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| {
            window.minimize();
        }
    ));

    let max = Button::new();
    max.set_size_request(12, 12);
    max.set_valign(Align::Center);
    max.set_halign(Align::Center);
    max.add_css_class("cl-light");
    max.add_css_class("cl-max");
    max.set_tooltip_text(Some("Zmaksymalizuj"));
    max.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| {
            if window.is_maximized() {
                window.unmaximize();
            } else {
                window.maximize();
            }
        }
    ));

    box_.append(&close);
    box_.append(&min);
    box_.append(&max);
    box_
}

/// Wyśrodkowany nagłówek małego okna Calcite (wzorowany na Amethyst):
/// kolorowy kafelek `52×52`, tytuł `20px` i krótkie zdanie pod spodem.
pub fn hero(tile_widget: &GtkBox, title: &str, subtitle: &str) -> GtkBox {
    let box_ = GtkBox::new(Orientation::Vertical, 6);
    box_.set_halign(Align::Center);
    box_.set_margin_bottom(8);
    tile_widget.set_margin_bottom(6);
    box_.append(tile_widget);

    let title_lbl = Label::new(Some(title));
    title_lbl.add_css_class("cl-heading");
    title_lbl.set_justify(Justification::Center);
    title_lbl.set_wrap(true);
    title_lbl.set_max_width_chars(32);
    box_.append(&title_lbl);

    if !subtitle.is_empty() {
        let sub_lbl = Label::new(Some(subtitle));
        sub_lbl.add_css_class("cl-body");
        sub_lbl.set_justify(Justification::Center);
        sub_lbl.set_wrap(true);
        sub_lbl.set_max_width_chars(38);
        box_.append(&sub_lbl);
    }

    box_
}

/// Czyste okno dialogowe w stylu Calcite (wzór 1:1 z Amethyst):
/// brak paska `adw::HeaderBar`, same światła macOS po lewej w `WindowHandle`,
/// treść bezpośrednio na tle okna (bez zewnętrznej karty-w-karcie) i pełna stopka `.cl-footer`.
pub struct CustomDialog {
    pub window: Window,
    pub content_area: GtkBox,
    pub action_area: GtkBox,
    pub footer: GtkBox,
}

impl CustomDialog {
    pub fn new(title: &str, modal: bool) -> Self {
        let window = Window::builder()
            .title(title)
            .modal(modal)
            .hide_on_close(true)
            .default_width(crate::gui::DEFAULT_DIALOG_WIDTH.max(440))
            .default_height(crate::gui::DEFAULT_DIALOG_HEIGHT)
            .build();

        window.add_css_class("cl-window");
        window.add_css_class("crystal-portal-dialog");
        // Ukryj pasek tytułu GTK/Adwaita — światła macOS są w czystym `.cl-toolbar`.
        window.set_titlebar(Some(&GtkBox::builder().visible(false).build()));

        let toolbar = GtkBox::new(Orientation::Horizontal, 8);
        toolbar.add_css_class("cl-toolbar");
        toolbar.append(&traffic_lights(&window));
        let spacer = GtkBox::new(Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        toolbar.append(&spacer);

        let handle = WindowHandle::new();
        handle.set_child(Some(&toolbar));

        let content_area = GtkBox::builder()
            .orientation(Orientation::Vertical)
            .spacing(14)
            .margin_top(6)
            .margin_bottom(22)
            .margin_start(28)
            .margin_end(28)
            .vexpand(true)
            .build();

        let footer = GtkBox::new(Orientation::Horizontal, 8);
        footer.set_hexpand(true);
        footer.add_css_class("cl-footer");

        let action_area = GtkBox::new(Orientation::Horizontal, 8);
        action_area.set_halign(Align::End);
        action_area.set_hexpand(true);
        footer.append(&action_area);

        let main_box = GtkBox::new(Orientation::Vertical, 0);
        main_box.append(&handle);
        main_box.append(&content_area);
        main_box.append(&footer);

        window.set_child(Some(&main_box));

        Self {
            window,
            content_area,
            action_area,
            footer,
        }
    }
}
