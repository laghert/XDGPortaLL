use {
    crate::gui::{PortalDispatcher, UiError, UiProxy},
    gtk4::{
        Align, Box as GtkBox, Button, CheckButton, Label, ListBox, ListBoxRow, Orientation,
        PolicyType, ScrolledWindow, SelectionMode,
        glib::{self, MainContext},
        prelude::*,
    },
    rust_i18n::t,
    std::{collections::HashMap, rc::Rc},
    tokio::sync::oneshot::Receiver as OneshotReceiver,
    zbus::OwnedVariant,
};

#[derive(Debug, Clone)]
pub struct UsbDevice {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub serial: Option<String>,
    pub access_options: HashMap<String, OwnedVariant>,
}

pub struct UsbUi {
    pub app_id: String,
    pub parent_window: String,
    pub activation_token: Option<String>,
    pub devices: Vec<UsbDevice>,
}

pub struct UsbResult {
    pub devices: Vec<(String, HashMap<String, OwnedVariant>)>,
}

impl UsbUi {
    pub async fn run(self, proxy: &UiProxy) -> Result<UsbResult, UiError> {
        crate::gui::run_ui_task(
            proxy,
            |send, context, close_on_close| self.run_impl(send, context, close_on_close),
            || UiError::Closed,
        )
        .await
    }

    fn run_impl(
        self,
        send: crate::gui::UiDispatcher<Result<UsbResult, UiError>>,
        context: MainContext,
        close_on_close: OneshotReceiver<()>,
    ) {
        let dialog = crate::gui::dialog::CustomDialog::new("Dostęp do urządzeń USB", true);
        dialog.window.set_default_width(440);
        dialog.window.set_default_height(310);

        let cancel_button = Button::with_label(&t!("cancel_action"));
        cancel_button.add_css_class("cl-btn");
        let ok_button = Button::with_label(&t!("allow_action"));
        ok_button.add_css_class("cl-btn");
        ok_button.add_css_class("primary");
        ok_button.set_sensitive(false);

        dialog.action_area.append(&cancel_button);
        dialog.action_area.append(&ok_button);

        let hero_tile = crate::gui::icons::tile(crate::gui::icons::Glyph::Usb, "orange", 52);
        let hero_sub = "Wybierz, które urządzenia może zobaczyć ten program.";
        dialog.content_area.append(&crate::gui::dialog::hero(
            &hero_tile,
            "Dostęp do urządzenia USB",
            hero_sub,
        ));

        let card = GtkBox::new(Orientation::Vertical, 0);
        card.add_css_class("cl-group");
        card.set_overflow(gtk4::Overflow::Hidden);

        let scrolled_window = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .propagate_natural_height(true)
            .max_content_height(240)
            .build();
        scrolled_window.add_css_class("cl-clean-scroll");
        card.append(&scrolled_window);
        dialog.content_area.append(&card);

        let list_box = ListBox::new();
        list_box.set_selection_mode(SelectionMode::None);
        list_box.add_css_class("cl-list");
        scrolled_window.set_child(Some(&list_box));

        let checks: Rc<Vec<CheckButton>> =
            Rc::new(self.devices.iter().map(|_| CheckButton::new()).collect());

        let weak_checks: Rc<Vec<glib::WeakRef<CheckButton>>> =
            Rc::new(checks.iter().map(|c| c.downgrade()).collect());

        for (i, device) in self.devices.iter().enumerate() {
            let row = ListBoxRow::new();
            let hbox = GtkBox::new(Orientation::Horizontal, 12);
            hbox.set_valign(Align::Center);
            hbox.set_margin_top(4);
            hbox.set_margin_bottom(4);

            let dev_tile = crate::gui::icons::tile(crate::gui::icons::Glyph::Camera, "gray", 32);
            hbox.append(&dev_tile);

            let vbox = GtkBox::new(Orientation::Vertical, 2);
            vbox.set_hexpand(true);
            vbox.set_valign(Align::Center);
            let title_label = Label::builder()
                .label(&device.title)
                .halign(Align::Start)
                .build();
            title_label.add_css_class("cl-name");
            let subtitle_label = Label::builder()
                .label(&device.subtitle)
                .halign(Align::Start)
                .build();
            subtitle_label.add_css_class("cl-dim");

            vbox.append(&title_label);
            vbox.append(&subtitle_label);
            hbox.append(&vbox);

            if let Some(serial) = &device.serial {
                row.set_tooltip_text(Some(&format!("Numer seryjny: {serial}")));
            }

            let check = &checks[i];
            check.set_valign(Align::Center);
            hbox.append(check);

            row.set_child(Some(&hbox));
            list_box.append(&row);

            let weak_checks_clone = weak_checks.clone();
            check.connect_toggled(glib::clone!(
                #[weak]
                ok_button,
                move |_| {
                    let any_checked = weak_checks_clone
                        .iter()
                        .filter_map(|w| w.upgrade())
                        .any(|c| c.is_active());
                    ok_button.set_sensitive(any_checked);
                }
            ));
        }

        let devices = self.devices;
        let window = dialog.window.clone();

        let send_close = send.clone();
        window.connect_close_request(move |_| {
            let _ = send_close.dispatch(Err(UiError::Rejected));
            glib::Propagation::Proceed
        });

        let send_cancel = send.clone();
        cancel_button.connect_clicked(glib::clone!(
            #[weak]
            window,
            move |_| {
                let _ = send_cancel.dispatch(Err(UiError::Rejected));
                window.close();
            }
        ));

        let send_ok = send.clone();
        let checks_weak_ok = weak_checks.clone();
        ok_button.connect_clicked(glib::clone!(
            #[weak]
            window,
            move |_| {
                let mut selected = Vec::with_capacity(checks_weak_ok.len());
                for (i, check_weak) in checks_weak_ok.iter().enumerate() {
                    if let Some(check) = check_weak.upgrade()
                        && check.is_active()
                    {
                        selected.push((devices[i].id.clone(), devices[i].access_options.clone()));
                    }
                }
                let res = if selected.is_empty() {
                    Err(UiError::Rejected)
                } else {
                    Ok(UsbResult { devices: selected })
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
