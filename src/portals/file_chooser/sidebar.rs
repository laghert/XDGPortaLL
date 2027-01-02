//! Panel boczny okna wyboru pliku: ulubione, zakładki, dyski i sieć.
//!
//! Ikony są rysowane samą kreską w kolorze akcentu, bez tła pod spodem.

use {
    super::{
        disks::{self, Disk},
        state,
    },
    crate::gui::icons::{Glyph, glyph_image},
    gtk4::{
        Align, Box as GtkBox, Button, Entry, GestureClick, Label, LevelBar, MountOperation,
        Orientation, Popover, ScrolledWindow, Window, gio, glib, pango, prelude::*,
    },
    std::{
        cell::{Cell, RefCell},
        path::{Path, PathBuf},
        rc::Rc,
        time::Duration,
    },
};

/// Miejsce, które pokazuje lista plików.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    Recent,
    Dir(PathBuf),
}

type Navigate = Rc<dyn Fn(Location)>;

struct Inner {
    list: GtkBox,
    window: Window,
    show_recent: bool,
    navigate: Navigate,
    current: RefCell<Location>,
    /// Przyciski, które da się podświetlić, razem z ich miejscem.
    rows: RefCell<Vec<(Location, GtkBox)>>,
    bus: Option<gio::DBusConnection>,
    disks: RefCell<Vec<Disk>>,
    /// Trzyma subskrypcję zmian UDisks2 tak długo jak panel.
    udisks_watch: RefCell<Option<gio::SignalSubscription>>,
}

#[derive(Clone)]
pub struct Sidebar {
    pub widget: ScrolledWindow,
    inner: Rc<Inner>,
}

impl Sidebar {
    pub fn new(window: &Window, current: Location, show_recent: bool, navigate: Navigate) -> Self {
        let list = GtkBox::new(Orientation::Vertical, 1);
        let widget = ScrolledWindow::new();
        widget.set_child(Some(&list));
        widget.set_vexpand(true);
        widget.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);

        let sidebar = Self {
            widget,
            inner: Rc::new(Inner {
                list,
                window: window.clone(),
                show_recent,
                navigate,
                current: RefCell::new(current),
                rows: RefCell::new(Vec::new()),
                bus: disks::bus(),
                disks: RefCell::default(),
                udisks_watch: RefCell::default(),
            }),
        };
        sidebar.rebuild();
        sidebar.watch_volumes();
        sidebar.watch_disks();
        sidebar
    }

    pub fn set_current(&self, location: &Location) {
        *self.inner.current.borrow_mut() = location.clone();
        for (place, row) in self.inner.rows.borrow().iter() {
            if place == location {
                row.add_css_class("active");
            } else {
                row.remove_css_class("active");
            }
        }
    }

    /// Dyski pojawiają się i znikają, kiedy okno jest otwarte.
    fn watch_volumes(&self) {
        let monitor = gio::VolumeMonitor::get();
        let weak = Rc::downgrade(&self.inner);
        let widget = self.widget.clone();
        let refresh: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(inner) = weak.upgrade() {
                let sidebar = Sidebar {
                    widget: widget.clone(),
                    inner,
                };
                // Po zakończeniu sygnału, żeby monitor miał już nowy stan.
                glib::idle_add_local_once(move || sidebar.rebuild());
            }
        });

        let ids = [
            {
                let r = refresh.clone();
                monitor.connect_mount_added(move |_, _| r())
            },
            {
                let r = refresh.clone();
                monitor.connect_mount_removed(move |_, _| r())
            },
            {
                let r = refresh.clone();
                monitor.connect_volume_added(move |_, _| r())
            },
            {
                let r = refresh.clone();
                monitor.connect_volume_removed(move |_, _| r())
            },
        ];
        // Monitor żyje tak długo jak proces portalu: odpinamy się razem z oknem.
        let ids = RefCell::new(Some(ids));
        self.inner.window.connect_destroy(move |_| {
            for id in ids.borrow_mut().take().into_iter().flatten() {
                monitor.disconnect(id);
            }
        });
    }

    fn watch_disks(&self) {
        let Some(bus) = self.inner.bus.clone() else {
            return;
        };
        let weak = Rc::downgrade(&self.inner);
        let widget = self.widget.clone();
        // UDisks2 zgłasza jedną zmianę wieloma sygnałami: odświeżamy raz.
        let pending = Rc::new(Cell::new(false));
        let subscription = disks::watch(&bus, move || {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            if pending.replace(true) {
                return;
            }
            let sidebar = Sidebar {
                widget: widget.clone(),
                inner,
            };
            let pending = pending.clone();
            glib::timeout_add_local_once(Duration::from_millis(200), move || {
                pending.set(false);
                sidebar.refresh_disks();
            });
        });
        *self.inner.udisks_watch.borrow_mut() = Some(subscription);
        self.refresh_disks();
    }

    fn refresh_disks(&self) {
        let Some(bus) = &self.inner.bus else { return };
        let sidebar = self.clone();
        disks::list(bus, move |found| {
            if *sidebar.inner.disks.borrow() != found {
                *sidebar.inner.disks.borrow_mut() = found;
                sidebar.rebuild();
            }
        });
    }

    pub fn rebuild(&self) {
        let inner = &self.inner;
        while let Some(child) = inner.list.first_child() {
            inner.list.remove(&child);
        }
        inner.rows.borrow_mut().clear();

        self.favorites();
        self.bookmarks();
        self.drives();
        self.network();

        let current = inner.current.borrow().clone();
        self.set_current(&current);
    }

    fn section(&self, title: &str) {
        let label = Label::new(Some(title));
        label.set_xalign(0.0);
        label.add_css_class("fc-caps");
        self.inner.list.append(&label);
    }

    /// Wiersz: główny przycisk i opcjonalnie mały przycisk z boku.
    fn row(
        &self,
        glyph: Glyph,
        name: &str,
        place: Option<Location>,
        extra: Option<&Button>,
    ) -> (GtkBox, Button) {
        let content = GtkBox::new(Orientation::Horizontal, 9);
        content.append(&glyph_image(glyph, &crate::gui::theme::accent_hex(), 17));
        let label = Label::new(Some(name));
        label.set_xalign(0.0);
        label.set_hexpand(true);
        label.set_ellipsize(pango::EllipsizeMode::End);
        content.append(&label);

        let button = Button::new();
        button.set_child(Some(&content));
        button.set_hexpand(true);
        button.add_css_class("fc-place");

        let row = GtkBox::new(Orientation::Horizontal, 2);
        row.add_css_class("fc-place-row");
        row.append(&button);
        if let Some(extra) = extra {
            row.append(extra);
        }
        self.inner.list.append(&row);

        if let Some(place) = place {
            let navigate = self.inner.navigate.clone();
            let target = place.clone();
            button.connect_clicked(move |_| navigate(target.clone()));
            self.inner.rows.borrow_mut().push((place, row.clone()));
        }
        (row, button)
    }

    fn favorites(&self) {
        self.section("Ulubione");
        if self.inner.show_recent {
            self.row(Glyph::Recent, "Ostatnie", Some(Location::Recent), None);
        }
        let home = glib::home_dir();
        self.row(
            Glyph::Home,
            "Domowy",
            Some(Location::Dir(home.clone())),
            None,
        );

        use glib::UserDirectory as Dir;
        let specials = [
            (Dir::Desktop, "Pulpit", Glyph::Desktop),
            (Dir::Documents, "Dokumenty", Glyph::Documents),
            (Dir::Downloads, "Pobrane", Glyph::Downloads),
            (Dir::Pictures, "Obrazy", Glyph::Pictures),
            (Dir::Music, "Muzyka", Glyph::Music),
            (Dir::Videos, "Wideo", Glyph::Videos),
        ];
        for (dir, name, glyph) in specials {
            if let Some(path) = glib::user_special_dir(dir)
                && path != home
                && path.is_dir()
            {
                self.row(glyph, name, Some(Location::Dir(path)), None);
            }
        }
    }

    fn bookmarks(&self) {
        let bookmarks: Vec<_> = state::bookmarks()
            .into_iter()
            .filter(|b| b.path.is_dir())
            .collect();
        if bookmarks.is_empty() {
            return;
        }
        self.section("Zakładki");
        for bookmark in bookmarks {
            let (row, button) = self.row(
                Glyph::Folder,
                &bookmark.label,
                Some(Location::Dir(bookmark.path.clone())),
                None,
            );
            button.set_tooltip_text(Some(&format!(
                "{}\nPrawy przycisk: usuń z zakładek",
                bookmark.path.display()
            )));

            let click = GestureClick::new();
            click.set_button(3);
            let sidebar = self.clone();
            let path = bookmark.path.clone();
            let anchor = row.clone();
            click.connect_pressed(move |_, _, _, _| {
                let remove = Button::with_label("Usuń z zakładek");
                remove.add_css_class("fc-menu-item");
                let pop = Popover::new();
                pop.set_child(Some(&remove));
                pop.set_parent(&anchor);
                pop.connect_closed(|p| {
                    let p = p.clone();
                    glib::idle_add_local_once(move || p.unparent());
                });
                let sidebar = sidebar.clone();
                let path = path.clone();
                let weak = pop.downgrade();
                remove.connect_clicked(move |_| {
                    if let Some(p) = weak.upgrade() {
                        p.popdown();
                    }
                    if let Err(err) = state::remove_bookmark(&path) {
                        tracing::warn!(%err, "Nie udało się usunąć zakładki");
                    }
                    let sidebar = sidebar.clone();
                    glib::idle_add_local_once(move || sidebar.rebuild());
                });
                pop.popup();
            });
            row.add_controller(click);
        }
    }

    fn drives(&self) {
        self.section("Urządzenia");
        let (row, button) = self.row(
            Glyph::Computer,
            "Komputer",
            Some(Location::Dir(PathBuf::from("/"))),
            None,
        );
        // Na systemie z obrazem `/` jest tylko do odczytu, więc miejsce bierzemy z katalogu domowego.
        add_usage(&row, &button, &glib::home_dir());

        let mut seen: Vec<PathBuf> = vec![PathBuf::from("/"), glib::home_dir()];
        for disk in self.inner.disks.borrow().iter() {
            seen.extend(disk.mount_point.clone());
            self.disk_row(disk);
        }

        // To, czego UDisks2 nie zna: telefony, aparaty i udziały podłączone przez GIO.
        for mount in gio::VolumeMonitor::get().mounts() {
            if mount.is_shadowed() {
                continue;
            }
            let Some(path) = mount.root().path() else {
                continue;
            };
            if seen.contains(&path) || is_network_path(&path) {
                continue;
            }
            seen.push(path.clone());

            let removable = mount.drive().is_some_and(|d| d.is_removable());
            let eject = (mount.can_eject() || mount.can_unmount())
                .then(|| eject_button(&self.inner.window, &mount));
            let (row, button) = self.row(
                if removable { Glyph::Usb } else { Glyph::Drive },
                &mount.name(),
                Some(Location::Dir(path.clone())),
                eject.as_ref(),
            );
            add_usage(&row, &button, &path);
        }
    }

    fn disk_row(&self, disk: &Disk) {
        let glyph = if disk.removable {
            Glyph::Usb
        } else {
            Glyph::Drive
        };
        let Some(bus) = self.inner.bus.clone() else {
            return;
        };
        let window = self.inner.window.clone();

        if let Some(path) = &disk.mount_point {
            let eject = eject_icon(if disk.removable { "Wysuń" } else { "Odłącz" });
            let target = disk.clone();
            eject.connect_clicked(move |button| {
                button.set_sensitive(false);
                let button = button.clone();
                let window = window.clone();
                disks::unmount(&bus, &target, move |result| {
                    if let Err(err) = result {
                        button.set_sensitive(true);
                        show_error(&window, "Nie udało się odłączyć", &err);
                    }
                });
            });
            let (row, button) = self.row(
                glyph,
                &disk.name,
                Some(Location::Dir(path.clone())),
                Some(&eject),
            );
            add_usage(&row, &button, path);
            return;
        }

        let (row, button) = self.row(glyph, &disk.name, None, None);
        row.add_css_class("unmounted");
        button.set_tooltip_text(Some("Kliknij, aby podłączyć"));
        let navigate = self.inner.navigate.clone();
        let target = disk.clone();
        button.connect_clicked(move |button| {
            button.set_sensitive(false);
            let button = button.clone();
            let window = window.clone();
            let navigate = navigate.clone();
            disks::mount(&bus, &target, move |result| {
                button.set_sensitive(true);
                match result {
                    Ok(path) => navigate(Location::Dir(path)),
                    Err(err) => show_error(&window, "Nie udało się podłączyć dysku", &err),
                }
            });
        });
    }

    fn network(&self) {
        let mut titled = false;
        let mut title = || {
            if !std::mem::replace(&mut titled, true) {
                self.section("Sieć");
            }
        };
        for mount in gio::VolumeMonitor::get().mounts() {
            if mount.is_shadowed() {
                continue;
            }
            let Some(path) = mount.root().path() else {
                continue;
            };
            if mount.root().is_native() && !is_network_path(&path) {
                continue;
            }
            let eject = mount
                .can_unmount()
                .then(|| eject_button(&self.inner.window, &mount));
            title();
            self.row(
                Glyph::Network,
                &mount.name(),
                Some(Location::Dir(path)),
                eject.as_ref(),
            );
        }

        if can_connect_to_servers() {
            title();
            let (row, button) = self.row(Glyph::Plus, "Połącz z serwerem…", None, None);
            let window = self.inner.window.clone();
            let navigate = self.inner.navigate.clone();
            button.connect_clicked(move |_| connect_to_server(&row, &window, navigate.clone()));
        }
    }
}

fn can_connect_to_servers() -> bool {
    gio::Vfs::default()
        .supported_uri_schemes()
        .iter()
        .any(|s| s == "smb" || s == "sftp")
}

fn is_network_path(path: &Path) -> bool {
    gio::File::for_path(path)
        .query_filesystem_info("filesystem::remote", gio::Cancellable::NONE)
        .is_ok_and(|i| i.boolean("filesystem::remote"))
}

/// Pasek zajętości i wolne miejsce pod nazwą dysku.
fn add_usage(row: &GtkBox, button: &Button, path: &Path) {
    let Ok(info) = gio::File::for_path(path)
        .query_filesystem_info("filesystem::size,filesystem::free", gio::Cancellable::NONE)
    else {
        return;
    };
    let total = info.attribute_uint64("filesystem::size");
    let free = info.attribute_uint64("filesystem::free");
    if total == 0 {
        return;
    }
    let Some(content) = button.child() else {
        return;
    };

    let bar = LevelBar::for_interval(0.0, 1.0);
    bar.set_value(total.saturating_sub(free) as f64 / total as f64);
    bar.add_css_class("fc-usage");
    bar.set_margin_start(26);

    button.set_child(gtk4::Widget::NONE);
    let column = GtkBox::new(Orientation::Vertical, 4);
    column.append(&content);
    column.append(&bar);
    button.set_child(Some(&column));
    button.set_tooltip_text(Some(&format!(
        "{} wolne z {}",
        glib::format_size(free),
        glib::format_size(total)
    )));
    row.add_css_class("with-usage");
}

fn eject_icon(tooltip: &str) -> Button {
    let button = Button::new();
    button.set_child(Some(&glyph_image(
        Glyph::Eject,
        if crate::gui::theme::is_light_theme() {
            "#5d6271"
        } else {
            "#9a9dab"
        },
        14,
    )));
    button.add_css_class("fc-eject");
    button.set_valign(Align::Center);
    button.set_tooltip_text(Some(tooltip));
    button
}

fn eject_button(window: &Window, mount: &gio::Mount) -> Button {
    let button = eject_icon(if mount.can_eject() {
        "Wysuń"
    } else {
        "Odłącz"
    });
    let mount = mount.clone();
    let window = window.clone();
    button.connect_clicked(move |button| {
        button.set_sensitive(false);
        let operation = MountOperation::new(Some(&window));
        let window = window.clone();
        let button = button.clone();
        let done = move |result: Result<(), glib::Error>| {
            if let Err(err) = result {
                button.set_sensitive(true);
                show_error(&window, "Nie udało się odłączyć", &err);
            }
        };
        if mount.can_eject() {
            mount.eject_with_operation(
                gio::MountUnmountFlags::NONE,
                Some(&operation),
                gio::Cancellable::NONE,
                done,
            );
        } else {
            mount.unmount_with_operation(
                gio::MountUnmountFlags::NONE,
                Some(&operation),
                gio::Cancellable::NONE,
                done,
            );
        }
    });
    button
}

fn connect_to_server(anchor: &GtkBox, window: &Window, navigate: Navigate) {
    let column = GtkBox::new(Orientation::Vertical, 8);
    let entry = Entry::new();
    entry.set_placeholder_text(Some("smb://serwer/udział"));
    entry.set_width_chars(26);
    let connect = Button::with_label("Połącz");
    connect.add_css_class("cl-btn");
    connect.add_css_class("primary");
    column.append(&entry);
    column.append(&connect);

    let pop = Popover::new();
    pop.set_child(Some(&column));
    pop.set_parent(anchor);
    pop.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });

    let run = {
        let window = window.clone();
        let entry = entry.downgrade();
        let pop = pop.downgrade();
        move || {
            let (Some(entry), Some(pop)) = (entry.upgrade(), pop.upgrade()) else {
                return;
            };
            let address = entry.text().trim().to_owned();
            pop.popdown();
            if address.is_empty() {
                return;
            }
            let file = gio::File::for_uri(&address);
            let operation = MountOperation::new(Some(&window));
            let window = window.clone();
            let navigate = navigate.clone();
            let target = file.clone();
            file.mount_enclosing_volume(
                gio::MountMountFlags::NONE,
                Some(&operation),
                gio::Cancellable::NONE,
                move |result| {
                    let already = result
                        .as_ref()
                        .is_err_and(|e| e.matches(gio::IOErrorEnum::AlreadyMounted));
                    match result {
                        Err(err) if !already => {
                            show_error(&window, "Nie udało się połączyć", &err);
                        }
                        _ => {
                            if let Some(path) = target.path() {
                                navigate(Location::Dir(path));
                            }
                        }
                    }
                },
            );
        }
    };
    let activate = run.clone();
    connect.connect_clicked(move |_| run());
    entry.connect_activate(move |_| activate());
    pop.popup();
    entry.grab_focus();
}

pub fn show_error(window: &Window, title: &str, error: &dyn std::fmt::Display) {
    use libadwaita::prelude::{AdwDialogExt, AlertDialogExt};
    let alert = libadwaita::AlertDialog::new(Some(title), Some(&error.to_string()));
    alert.add_response("ok", "OK");
    alert.present(Some(window));
}
