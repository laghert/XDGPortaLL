use {
    crate::gui::{PortalDispatcher, UiError, UiProxy},
    gtk4::{
        Align, Box as GtkBox, Button, Entry, Image, Label, Orientation, gio,
        glib::{self, MainContext},
        prelude::{BoxExt, ButtonExt, EditableExt, GtkWindowExt, WidgetExt},
    },
    rust_i18n::t,
    tokio::sync::oneshot::Receiver as OneshotReceiver,
};

pub struct DynamicLauncherUi {
    pub app_id: String,
    pub parent_window: String,
    pub activation_token: Option<String>,
    pub name: String,
    pub editable_name: bool,
    /// 1 = application, 2 = web application.
    pub launcher_type: u32,
    pub modal: bool,
    pub icon_name: Option<String>,
    pub icon_data: Option<Vec<u8>>,
}

pub struct DynamicLauncherResult {
    pub name: String,
}

impl DynamicLauncherUi {
    pub async fn run(self, proxy: &UiProxy) -> Result<DynamicLauncherResult, UiError> {
        crate::gui::run_ui_task(
            proxy,
            |send, context, close_on_close| self.run_impl(send, context, close_on_close),
            || UiError::Closed,
        )
        .await
    }

    fn run_impl(
        mut self,
        send: crate::gui::UiDispatcher<Result<DynamicLauncherResult, UiError>>,
        context: MainContext,
        close_on_close: OneshotReceiver<()>,
    ) {
        // launcher_type 1 is an application launcher, 2 a web application. The
        // dialog said "web application" unconditionally, even for a plain
        // application launcher.
        let is_webapp = self.launcher_type == 2;
        let title = if is_webapp {
            "Dodaj aplikację WWW"
        } else {
            "Dodaj skrót do programów"
        };
        let subtitle = if is_webapp {
            "Program pojawi się w menu i możesz go przypiąć do docka."
        } else {
            "Program pojawi się w menu i możesz go przypiąć do docka."
        };

        let dialog = crate::gui::dialog::CustomDialog::new(title, self.modal);
        dialog.window.set_default_width(440);
        dialog.window.set_default_height(340);

        let cancel_button = Button::with_label(&t!("cancel_action"));
        cancel_button.add_css_class("cl-btn");
        let ok_button = Button::with_label(&t!("create_action"));
        ok_button.add_css_class("cl-btn");
        ok_button.add_css_class("primary");

        dialog.action_area.append(&cancel_button);
        dialog.action_area.append(&ok_button);

        let lead_tile = if let Some(bytes) = self.icon_data.take() {
            let bytes_glib = glib::Bytes::from_owned(bytes);
            let icon = gio::BytesIcon::new(&bytes_glib);
            let image = Image::from_gicon(&icon);
            image.set_pixel_size(56);
            let wrap = GtkBox::new(Orientation::Vertical, 0);
            wrap.set_halign(Align::Center);
            wrap.set_valign(Align::Center);
            wrap.append(&image);
            wrap
        } else {
            crate::gui::icons::tile(crate::gui::icons::Glyph::AppGrid, "green", 56)
        };
        dialog
            .content_area
            .append(&crate::gui::dialog::hero(&lead_tile, title, subtitle));

        let card = GtkBox::new(Orientation::Vertical, 6);
        card.add_css_class("cl-group");
        card.set_margin_top(4);

        let inner = GtkBox::new(Orientation::Vertical, 6);
        inner.set_margin_top(12);
        inner.set_margin_bottom(14);
        inner.set_margin_start(14);
        inner.set_margin_end(14);

        let name_label = Label::new(Some("Nazwa"));
        name_label.set_halign(Align::Start);
        name_label.add_css_class("cl-dim");
        inner.append(&name_label);

        let name_entry = Entry::new();
        name_entry.add_css_class("cl-field");
        name_entry.set_hexpand(true);
        name_entry.set_text(&self.name);
        name_entry.set_editable(self.editable_name);
        inner.append(&name_entry);

        card.append(&inner);
        dialog.content_area.append(&card);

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
        ok_button.connect_clicked(glib::clone!(
            #[weak]
            window,
            #[weak]
            name_entry,
            move |_| {
                let res = Ok(DynamicLauncherResult {
                    name: name_entry.text().into(),
                });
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
