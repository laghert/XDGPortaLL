use {
    gtk4::{Align, Box as GtkBox, Orientation, Window, prelude::*},
    libadwaita as adw,
};

/// A reusable custom dialog widget styled in CrystalDE Liquid Glass.
///
/// Builds a standard `gtk4::Window` with a glass `adw::HeaderBar`, a framed
/// content surface, and a unified pill-button action footer while preserving the
/// existing `window`, `content_area`, and `action_area` fields for portal callers.
pub struct CustomDialog {
    pub window: Window,
    pub content_area: GtkBox,
    pub action_area: GtkBox,
}

impl CustomDialog {
    pub fn new(title: &str, modal: bool) -> Self {
        let window = Window::builder()
            .title(title)
            .modal(modal)
            .hide_on_close(true)
            .default_width(crate::gui::DEFAULT_DIALOG_WIDTH.max(460))
            .default_height(crate::gui::DEFAULT_DIALOG_HEIGHT)
            .build();

        window.add_css_class("dialog");
        window.add_css_class("crystal-portal-dialog");

        let header = adw::HeaderBar::new();
        header.add_css_class("flat");
        header.add_css_class("crystal-dialog-header");
        let title_widget = adw::WindowTitle::new(title, "");
        header.set_title_widget(Some(&title_widget));
        window.set_titlebar(Some(&header));

        let main_box = GtkBox::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .margin_top(14)
            .margin_bottom(16)
            .margin_start(16)
            .margin_end(16)
            .build();
        main_box.add_css_class("crystal-dialog-shell");

        let content_area = GtkBox::new(Orientation::Vertical, 10);
        content_area.set_vexpand(true);
        content_area.add_css_class("crystal-dialog-card");

        let action_area = GtkBox::new(Orientation::Horizontal, 10);
        action_area.set_halign(Align::End);
        action_area.add_css_class("crystal-dialog-footer");

        main_box.append(&content_area);
        main_box.append(&action_area);

        window.set_child(Some(&main_box));

        Self {
            window,
            content_area,
            action_area,
        }
    }
}
