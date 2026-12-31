use {
    crate::gui::{PortalDispatcher, UiError, UiProxy},
    gtk4::{
        Align, Box as GtkBox, Button, Entry, Image, Label, Orientation,
        glib::{self, MainContext},
        prelude::{BoxExt, ButtonExt, EditableExt, GtkWindowExt, WidgetExt},
    },
    rust_i18n::t,
    std::{borrow::Cow, path::Path},
    tokio::sync::oneshot::Receiver as OneshotReceiver,
};

pub struct AccountUi {
    pub app_id: String,
    pub parent_window: String,
    pub activation_token: Option<String>,
    pub user_name: String,
    pub real_name: String,
    pub icon_file: String,
    pub reason: Option<String>,
}

pub struct AccountResult {
    pub user_name: String,
    pub real_name: String,
    pub image: String,
}

impl AccountUi {
    pub async fn run(self, proxy: &UiProxy) -> Result<AccountResult, UiError> {
        crate::gui::run_ui_task(
            proxy,
            |send, context, close_on_close| self.run_impl(send, context, close_on_close),
            || UiError::Closed,
        )
        .await
    }

    fn run_impl(
        self,
        send: crate::gui::UiDispatcher<Result<AccountResult, UiError>>,
        context: MainContext,
        close_on_close: OneshotReceiver<()>,
    ) {
        let title = t!("share_information");
        let subtitle: Cow<'_, str> = match &self.reason {
            Some(reason) => format!(
                "{} ({})",
                t!("application_wants_to_access_information"),
                reason
            )
            .into(),
            None => t!("application_wants_to_access_information"),
        };
        let dialog = crate::gui::dialog::CustomDialog::new(&title, true);

        let cancel_button = Button::with_label(&t!("deny_action"));
        cancel_button.add_css_class("cl-btn");
        let ok_button = Button::with_label(&t!("share_action"));
        ok_button.add_css_class("cl-btn");
        ok_button.add_css_class("primary");

        dialog.action_area.append(&cancel_button);
        dialog.action_area.append(&ok_button);

        let lead_tile = if !self.icon_file.is_empty() && Path::new(&self.icon_file).exists() {
            let image = Image::from_file(&self.icon_file);
            image.set_pixel_size(56);
            let wrap = GtkBox::new(Orientation::Vertical, 0);
            wrap.set_halign(Align::Center);
            wrap.set_valign(Align::Center);
            wrap.append(&image);
            wrap
        } else {
            crate::gui::icons::tile(crate::gui::icons::Glyph::User, "blue", 56)
        };
        dialog
            .content_area
            .append(&crate::gui::dialog::hero(&lead_tile, &title, &subtitle));

        let card = GtkBox::new(Orientation::Vertical, 0);
        card.add_css_class("cl-group");

        let real_row = GtkBox::new(Orientation::Vertical, 4);
        real_row.set_margin_top(10);
        real_row.set_margin_bottom(10);
        real_row.set_margin_start(14);
        real_row.set_margin_end(14);
        let real_lbl = Label::new(Some("Imię i nazwisko"));
        real_lbl.set_xalign(0.0);
        real_lbl.add_css_class("cl-dim");
        let real_name_entry = Entry::new();
        real_name_entry.add_css_class("cl-field");
        real_name_entry.set_text(&self.real_name);
        real_row.append(&real_lbl);
        real_row.append(&real_name_entry);

        let user_row = GtkBox::new(Orientation::Vertical, 4);
        user_row.set_margin_top(10);
        user_row.set_margin_bottom(12);
        user_row.set_margin_start(14);
        user_row.set_margin_end(14);
        let user_lbl = Label::new(Some("Nazwa użytkownika"));
        user_lbl.set_xalign(0.0);
        user_lbl.add_css_class("cl-dim");
        let user_name_entry = Entry::new();
        user_name_entry.add_css_class("cl-field");
        user_name_entry.set_text(&self.user_name);
        user_row.append(&user_lbl);
        user_row.append(&user_name_entry);

        card.append(&real_row);
        card.append(&user_row);
        dialog.content_area.append(&card);

        // `self` is owned and `icon_file` is not read again below, so move it
        // out rather than cloning. The later uses only touch `parent_window`
        // and `activation_token`, which are separate fields.
        let icon_file = self.icon_file;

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
            user_name_entry,
            #[weak]
            real_name_entry,
            move |_| {
                // AccountsService may supply a plain path; convert it to a
                // file:// URI as required by the portal specification.
                let image_uri = if !icon_file.is_empty() {
                    if let Ok(uri) = glib::filename_to_uri(&icon_file, None) {
                        uri.into()
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                };

                // The user can edit their name in the entries before sharing,
                // so we return the contents of the Entry widgets rather than
                // the original self.user_name / self.real_name.
                let res = Ok(AccountResult {
                    user_name: user_name_entry.text().into(),
                    real_name: real_name_entry.text().into(),
                    image: image_uri,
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
