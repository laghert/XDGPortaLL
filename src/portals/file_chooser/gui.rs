use {
    crate::gui::{PortalDispatcher, UiError, UiProxy},
    gtk4::{
        Align, Box as GtkBox, Button, CheckButton, CustomFilter, CustomSorter, DirectoryList,
        DropDown, Entry, EventControllerKey, FileFilter, FilterChange, FilterListModel, Image,
        Label, ListBox, ListBoxRow, ListItem, ListView, MultiSelection, Ordering, Orientation,
        PolicyType, Popover, RecentData, RecentManager, ScrolledWindow, SearchBar, SearchEntry, SelectionModel,
        SignalListItemFactory, SingleSelection, SortListModel, SorterChange, StringList,
        ToggleButton, gdk,
        gio::{self, prelude::ListModelExt},
        glib::{self, MainContext},
        prelude::{
            BoxExt, ButtonExt, Cast, CheckButtonExt, EditableExt, EntryExt, FileExt, FilterExt,
            GtkWindowExt, ListBoxRowExt, ListItemExt, ObjectExt, PopoverExt, RecentManagerExt,
            SelectionModelExt, SorterExt, ToggleButtonExt, WidgetExt,
        },
    },
    libadwaita as adw,
    libadwaita::prelude::{AdwDialogExt, AlertDialogExt},
    rust_i18n::t,
    std::{
        borrow::Cow,
        cell::{Cell, RefCell},
        cmp::Ordering as CmpOrdering,
        fs,
        path::PathBuf,
        rc::Rc,
        time::Duration,
    },
    tokio::sync::{mpsc, oneshot::Receiver as OneshotReceiver},
};

#[cfg(test)]
use std::{hint::black_box, ptr};

#[derive(Debug, Eq, PartialEq, Clone)]
pub struct Filter {
    pub name: String,
    pub elements: Vec<FilterKind>,
}

#[derive(Debug, Eq, PartialEq, Clone)]
pub enum FilterKind {
    Glob(String),
    Mime(String),
}

pub struct Choice {
    pub id: String,
    pub label: String,
    pub default: String,
    pub variants: Vec<ChoiceVariant>,
}

pub struct ChoiceVariant {
    pub id: String,
    pub label: String,
}

pub struct FinalChoice {
    pub id: String,
    pub variant_id: String,
}

pub struct FileChooserUi {
    pub title: String,
    pub multiple: bool,
    pub accept_label: Option<String>,
    pub modal: bool,
    pub directory: bool,
    pub filters: Option<Vec<Filter>>,
    pub current_filter: Option<Filter>,
    pub current_name: Option<String>,
    pub current_folder: Option<String>,
    pub current_filename: Option<String>,
    pub choices: Option<Vec<Choice>>,
    pub save: bool,
    pub parent_window: String,
    pub activation_token: Option<String>,
    pub app_id: String,
}

pub struct FileChooserResult {
    pub uris: Vec<String>,
    pub current_filter: Option<Filter>,
    pub final_choices: Option<Vec<FinalChoice>>,
    pub writeable: bool,
}

pub fn effective_filters<'a>(
    filters: Option<&'a [Filter]>,
    current_filter: Option<&'a Filter>,
) -> (Cow<'a, [Filter]>, Option<usize>) {
    match filters {
        Some(list) if !list.is_empty() => {
            let selected =
                current_filter.and_then(|cur| list.iter().position(|f| f.name == cur.name));
            (Cow::Borrowed(list), selected)
        }
        _ => match current_filter {
            Some(cur) => (Cow::Owned(vec![cur.clone()]), Some(0)),
            None => (Cow::Owned(Vec::new()), None),
        },
    }
}

#[derive(Clone)]
struct SidebarPlace {
    label: String,
    glyph: crate::gui::icons::Glyph,
    color: &'static str,
    path: PathBuf,
}

fn collect_sidebar_places() -> Vec<SidebarPlace> {
    use crate::gui::icons::Glyph;

    let mut places = Vec::new();
    let home = glib::home_dir();

    places.push(SidebarPlace {
        label: "Domowy".into(),
        glyph: Glyph::Home,
        color: "blue",
        path: home.clone(),
    });

    let specials = [
        (glib::UserDirectory::Desktop, "Pulpit", Glyph::Desktop, "violet"),
        (glib::UserDirectory::Documents, "Dokumenty", Glyph::Documents, "orange"),
        (glib::UserDirectory::Downloads, "Pobrane", Glyph::Downloads, "green"),
        (glib::UserDirectory::Pictures, "Obrazy", Glyph::Pictures, "violet"),
        (glib::UserDirectory::Music, "Muzyka", Glyph::Music, "orange"),
        (glib::UserDirectory::Videos, "Wideo", Glyph::Videos, "blue"),
    ];

    for (dir_type, polish_name, glyph, color) in specials {
        if let Some(path) = glib::user_special_dir(dir_type)
            && path.exists()
            && !places.iter().any(|p| p.path == path)
        {
            places.push(SidebarPlace {
                label: polish_name.to_owned(),
                glyph,
                color,
                path,
            });
        }
    }

    // Zakładki GTK użytkownika (jeśli istnieją)
    let bookmarks_path = glib::user_config_dir().join("gtk-3.0/bookmarks");
    if let Ok(contents) = fs::read_to_string(&bookmarks_path) {
        for line in contents.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let (uri, custom_label) = match line.split_once(' ') {
                Some((u, l)) => (u, Some(l.trim())),
                None => (line, None),
            };
            let file = gio::File::for_uri(uri);
            if let Some(path) = file.path()
                && path.exists()
                && !places.iter().any(|p| p.path == path)
            {
                let label = custom_label
                    .filter(|l| !l.is_empty())
                    .map(str::to_owned)
                    .or_else(|| {
                        path.file_name()
                            .and_then(|n| n.to_str())
                            .map(str::to_owned)
                    })
                    .unwrap_or_else(|| path.display().to_string());
                places.push(SidebarPlace {
                    label,
                    glyph: Glyph::Folder,
                    color: "blue",
                    path,
                });
            }
        }
    }

    places.push(SidebarPlace {
        label: "Komputer".into(),
        glyph: Glyph::Computer,
        color: "gray",
        path: PathBuf::from("/"),
    });

    places
}

fn format_size(size: i64, is_dir: bool) -> String {
    if is_dir {
        return "—".into();
    }
    let s = size.max(0) as f64;
    if s < 1024.0 {
        format!("{size} B")
    } else if s < 1024.0 * 1024.0 {
        format!("{:.1} KB", s / 1024.0)
    } else if s < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", s / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", s / (1024.0 * 1024.0 * 1024.0))
    }
}

fn format_mtime(info: &gio::FileInfo) -> String {
    let Some(dt) = info.modification_date_time() else {
        return String::new();
    };
    if let Ok(now) = glib::DateTime::now_local() {
        let same_day = dt.year() == now.year()
            && dt.month() == now.month()
            && dt.day_of_month() == now.day_of_month();
        if same_day {
            return dt
                .format("%H:%M")
                .map(|s| format!("Dziś, {s}"))
                .unwrap_or_default();
        }
        let yesterday = now.add_days(-1);
        if let Ok(y) = yesterday
            && dt.year() == y.year()
            && dt.month() == y.month()
            && dt.day_of_month() == y.day_of_month()
        {
            return dt
                .format("%H:%M")
                .map(|s| format!("Wczoraj, {s}"))
                .unwrap_or_default();
        }
    }
    dt.format("%Y-%m-%d")
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn info_is_dir(info: &gio::FileInfo) -> bool {
    info.file_type() == gio::FileType::Directory
}

fn info_file(info: &gio::FileInfo) -> Option<gio::File> {
    info.attribute_object("standard::file")
        .and_then(|o| o.downcast::<gio::File>().ok())
}

fn is_hidden_info(info: &gio::FileInfo) -> bool {
    info.is_hidden()
        || info
            .name()
            .to_str()
            .is_some_and(|name| name.starts_with('.'))
}

fn matches_file_filter(info: &gio::FileInfo, filter: &FileFilter) -> bool {
    if info_is_dir(info) {
        return true;
    }
    filter.match_(info)
}

impl FileChooserUi {
    pub async fn run(self, proxy: &UiProxy) -> Result<FileChooserResult, UiError> {
        crate::gui::run_ui_task(
            proxy,
            |send, context, close_on_close| self.run_impl(send, context, close_on_close),
            || UiError::Closed,
        )
        .await
    }

    fn run_impl(
        mut self,
        send: crate::gui::UiDispatcher<Result<FileChooserResult, UiError>>,
        context: MainContext,
        close_on_close: OneshotReceiver<()>,
    ) {
        let accept_fallback = if self.save {
            t!("save_action").to_string()
        } else {
            t!("open_action").to_string()
        };
        let accept_label = self
            .accept_label
            .clone()
            .unwrap_or(accept_fallback);
        let cancel_label = t!("cancel_action").to_string();

        let title = if self.title.is_empty() {
            if self.save {
                "Save File".to_owned()
            } else if self.directory {
                "Select Folder".to_owned()
            } else {
                "Open File".to_owned()
            }
        } else {
            self.title.clone()
        };

        let initial_dir = self
            .current_folder
            .as_deref()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(|| {
                self.current_filename
                    .as_deref()
                    .and_then(|f| PathBuf::from(f).parent().map(PathBuf::from))
                    .filter(|p| p.is_dir())
            })
            .unwrap_or_else(glib::home_dir);

        let initial_name = self.current_name.clone().or_else(|| {
            self.current_filename
                .as_deref()
                .and_then(|f| std::path::Path::new(f).file_name().and_then(|n| n.to_str()))
                .map(str::to_owned)
        });

        let taken_filters = self.filters.take();
        let (offered, preselected_idx) =
            effective_filters(taken_filters.as_deref(), self.current_filter.as_ref());
        let offered: Vec<Filter> = match offered {
            Cow::Owned(list) => list,
            Cow::Borrowed(_) => taken_filters.unwrap_or_default(),
        };
        let gtk_filters: Vec<FileFilter> = offered.iter().map(map_filter).collect();

        // Czyste okno Calcite (1:1 z calcite::Shell / Quartz, bez adw::HeaderBar)
        let window = gtk4::Window::new();
        window.set_title(Some(&title));
        window.set_default_size(880, 560);
        window.set_modal(self.modal);
        window.add_css_class("cl-window");
        window.add_css_class("crystal-portal-dialog");
        window.add_css_class("macos-finder-window");
        window.set_titlebar(Some(&GtkBox::builder().visible(false).build()));

        // State
        let current_dir = Rc::new(RefCell::new(initial_dir.clone()));
        let history_back: Rc<RefCell<Vec<PathBuf>>> = Rc::new(RefCell::new(Vec::new()));
        let history_fwd: Rc<RefCell<Vec<PathBuf>>> = Rc::new(RefCell::new(Vec::new()));
        let show_hidden = Rc::new(Cell::new(false));
        let search_query = Rc::new(RefCell::new(String::new()));
        let active_filter_idx = Rc::new(Cell::new(preselected_idx));
        let read_only = Rc::new(Cell::new(false));
        let finished = Rc::new(Cell::new(false));

        let (done_tx, mut done_rx) = mpsc::channel::<()>(1);

        // DirectoryList (async GIO)
        let dir_list = DirectoryList::new(
            Some(
                "standard::name,standard::display-name,standard::type,standard::size,\
                 standard::icon,standard::is-hidden,standard::content-type,standard::file,\
                 time::modified",
            ),
            Some(&gio::File::for_path(&initial_dir)),
        );
        dir_list.set_monitored(true);

        // Filter model
        let gtk_filters_rc = Rc::new(gtk_filters);
        let directory_only = self.directory;
        let custom_filter = CustomFilter::new({
            let show_hidden = show_hidden.clone();
            let search_query = search_query.clone();
            let active_filter_idx = active_filter_idx.clone();
            let gtk_filters_rc = gtk_filters_rc.clone();
            move |obj| {
                let Some(info) = obj.downcast_ref::<gio::FileInfo>() else {
                    return false;
                };
                if !show_hidden.get() && is_hidden_info(info) {
                    return false;
                }
                if directory_only && !info_is_dir(info) {
                    return false;
                }
                let q = search_query.borrow();
                if !q.is_empty() {
                    let name = info.display_name().to_lowercase();
                    if !name.contains(&q.to_lowercase()) {
                        return false;
                    }
                }
                if let Some(idx) = active_filter_idx.get()
                    && let Some(gf) = gtk_filters_rc.get(idx)
                {
                    return matches_file_filter(info, gf);
                }
                true
            }
        });
        let filter_model = FilterListModel::new(Some(dir_list.clone()), Some(custom_filter.clone()));

        // Sorter: folders first, then case-insensitive alphabetical
        let sorter = CustomSorter::new(|a, b| {
            let (Some(fa), Some(fb)) = (
                a.downcast_ref::<gio::FileInfo>(),
                b.downcast_ref::<gio::FileInfo>(),
            ) else {
                return Ordering::Equal;
            };
            let da = info_is_dir(fa);
            let db = info_is_dir(fb);
            if da != db {
                return if da { Ordering::Smaller } else { Ordering::Larger };
            }
            let na = fa.display_name().to_lowercase();
            let nb = fb.display_name().to_lowercase();
            match na.cmp(&nb) {
                CmpOrdering::Less => Ordering::Smaller,
                CmpOrdering::Greater => Ordering::Larger,
                CmpOrdering::Equal => Ordering::Equal,
            }
        });
        let sort_model = SortListModel::new(Some(filter_model), Some(sorter.clone()));

        let selection: SelectionModel = if self.multiple && !self.save {
            MultiSelection::new(Some(sort_model.clone())).upcast()
        } else {
            SingleSelection::new(Some(sort_model.clone())).upcast()
        };
        if let Some(single) = selection.downcast_ref::<SingleSelection>() {
            single.set_autoselect(false);
            single.set_can_unselect(true);
        }

        // --- Lewy unoszący się panel boczny (1:1 z calcite::Shell / Quartz) ---
        let is_light = crate::gui::theme::is_light_theme();
        let places = collect_sidebar_places();
        let sidebar_list = ListBox::new();
        sidebar_list.add_css_class("navigation-sidebar");
        sidebar_list.set_selection_mode(gtk4::SelectionMode::Single);

        for place in &places {
            let row_box = GtkBox::new(Orientation::Horizontal, 10);
            row_box.set_valign(Align::Center);
            let tile = crate::gui::icons::tile(place.glyph, place.color, 24);
            let label = Label::new(Some(&place.label));
            label.set_xalign(0.0);
            label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            row_box.append(&tile);
            row_box.append(&label);

            let row = ListBoxRow::new();
            row.set_child(Some(&row_box));
            sidebar_list.append(&row);
        }

        let sidebar_scroll = ScrolledWindow::new();
        sidebar_scroll.set_child(Some(&sidebar_list));
        sidebar_scroll.set_vexpand(true);
        sidebar_scroll.set_policy(PolicyType::Never, PolicyType::Automatic);

        let side_lights_bar = GtkBox::new(Orientation::Horizontal, 6);
        side_lights_bar.set_height_request(28);
        side_lights_bar.set_margin_bottom(10);
        side_lights_bar.append(&crate::gui::dialog::traffic_lights(&window));
        let side_spacer = GtkBox::new(Orientation::Horizontal, 0);
        side_spacer.set_hexpand(true);
        side_lights_bar.append(&side_spacer);
        let side_handle = gtk4::WindowHandle::new();
        side_handle.set_child(Some(&side_lights_bar));

        let side_frame = GtkBox::builder()
            .orientation(Orientation::Vertical)
            .spacing(2)
            .width_request(212)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(8)
            .css_classes(["cl-sidebar"])
            .build();
        side_frame.append(&side_handle);
        side_frame.append(&sidebar_scroll);

        // --- Górny pasek narzędzi nad treścią (przezroczyste .cl-icon z równymi SVG) ---
        let back_btn = Button::new();
        back_btn.add_css_class("cl-icon");
        back_btn.set_child(Some(&crate::gui::icons::toolbar_icon(
            crate::gui::icons::ToolbarIcon::Back,
            is_light,
            16,
        )));
        back_btn.set_tooltip_text(Some("Wstecz"));
        back_btn.set_sensitive(false);

        let fwd_btn = Button::new();
        fwd_btn.add_css_class("cl-icon");
        fwd_btn.set_child(Some(&crate::gui::icons::toolbar_icon(
            crate::gui::icons::ToolbarIcon::Forward,
            is_light,
            16,
        )));
        fwd_btn.set_tooltip_text(Some("Dalej"));
        fwd_btn.set_sensitive(false);

        let nav_box = GtkBox::new(Orientation::Horizontal, 2);
        nav_box.append(&back_btn);
        nav_box.append(&fwd_btn);

        let up_btn = Button::new();
        up_btn.add_css_class("cl-icon");
        up_btn.set_child(Some(&crate::gui::icons::toolbar_icon(
            crate::gui::icons::ToolbarIcon::Up,
            is_light,
            16,
        )));
        up_btn.set_tooltip_text(Some("Folder nadrzędny (Alt+↑)"));

        // Klikalna ścieżka Calcite: okruszki na co dzień, edycja ręczna po kliknięciu lub Ctrl+L.
        let path_stack = gtk4::Stack::new();
        path_stack.set_hexpand(true);
        path_stack.set_transition_type(gtk4::StackTransitionType::Crossfade);
        path_stack.set_transition_duration(120);

        fn format_crumbs(path: &std::path::Path) -> String {
            let home = glib::home_dir();
            if let Ok(rel) = path.strip_prefix(&home) {
                if rel.as_os_str().is_empty() {
                    "Domowy".to_owned()
                } else {
                    rel.components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("  ›  ")
                }
            } else {
                let parts: Vec<String> = path
                    .components()
                    .filter_map(|c| match c {
                        std::path::Component::RootDir => None,
                        other => Some(other.as_os_str().to_string_lossy().into_owned()),
                    })
                    .collect();
                if parts.is_empty() {
                    "/".to_owned()
                } else {
                    parts.join("  ›  ")
                }
            }
        }

        let path_btn = Button::new();
        path_btn.add_css_class("cl-path-btn");
        path_btn.set_hexpand(true);
        path_btn.set_tooltip_text(Some("Kliknij lub naciśnij Ctrl+L, aby ręcznie edytować ścieżkę"));
        let path_btn_box = GtkBox::new(Orientation::Horizontal, 8);
        let path_btn_icon = crate::gui::icons::folder_icon(16);
        let path_btn_label = Label::new(Some(&format_crumbs(&initial_dir)));
        path_btn_label.set_xalign(0.0);
        path_btn_label.set_hexpand(true);
        path_btn_label.set_ellipsize(gtk4::pango::EllipsizeMode::Start);
        let path_edit_icon = crate::gui::icons::toolbar_icon(
            crate::gui::icons::ToolbarIcon::Edit,
            is_light,
            14,
        );
        path_edit_icon.set_opacity(0.55);
        path_btn_box.append(&path_btn_icon);
        path_btn_box.append(&path_btn_label);
        path_btn_box.append(&path_edit_icon);
        path_btn.set_child(Some(&path_btn_box));

        let path_entry = Entry::new();
        path_entry.set_hexpand(true);
        path_entry.set_text(&initial_dir.display().to_string());
        path_entry.set_placeholder_text(Some("Ścieżka folderu… (Enter zatwierdza, Esc cofa)"));
        path_entry.set_tooltip_text(Some("Enter nawiguje • Esc wraca do okruszków"));
        path_entry.add_css_class("cl-field");
        path_entry.add_css_class("finder-path-entry");

        path_stack.add_named(&path_btn, Some("crumbs"));
        path_stack.add_named(&path_entry, Some("edit"));
        path_stack.set_visible_child_name("crumbs");

        {
            let stack = path_stack.clone();
            let entry = path_entry.clone();
            let cur = current_dir.clone();
            path_btn.connect_clicked(move |_| {
                entry.set_text(&cur.borrow().display().to_string());
                stack.set_visible_child_name("edit");
                entry.grab_focus();
                entry.select_region(0, -1);
            });
        }

        let search_toggle = ToggleButton::new();
        search_toggle.add_css_class("cl-icon");
        search_toggle.set_child(Some(&crate::gui::icons::toolbar_icon(
            crate::gui::icons::ToolbarIcon::Search,
            is_light,
            16,
        )));
        search_toggle.set_tooltip_text(Some("Szukaj (Ctrl+F)"));

        let hidden_toggle = ToggleButton::new();
        hidden_toggle.add_css_class("cl-icon");
        hidden_toggle.set_child(Some(&crate::gui::icons::toolbar_icon(
            crate::gui::icons::ToolbarIcon::Eye,
            is_light,
            16,
        )));
        hidden_toggle.set_tooltip_text(Some("Pokaż ukryte pliki (Ctrl+H)"));

        let new_folder_btn = Button::new();
        new_folder_btn.add_css_class("cl-icon");
        new_folder_btn.set_child(Some(&crate::gui::icons::toolbar_icon(
            crate::gui::icons::ToolbarIcon::FolderNew,
            is_light,
            16,
        )));
        new_folder_btn.set_tooltip_text(Some("Nowy folder"));

        let toolbar_box = GtkBox::new(Orientation::Horizontal, 6);
        toolbar_box.add_css_class("cl-toolbar");
        toolbar_box.set_margin_top(2);
        toolbar_box.set_margin_bottom(8);
        toolbar_box.set_margin_start(14);
        toolbar_box.set_margin_end(16);
        toolbar_box.append(&nav_box);
        toolbar_box.append(&up_btn);
        toolbar_box.append(&path_stack);
        toolbar_box.append(&search_toggle);
        toolbar_box.append(&hidden_toggle);
        toolbar_box.append(&new_folder_btn);
        let toolbar_handle = gtk4::WindowHandle::new();
        toolbar_handle.set_child(Some(&toolbar_box));

        // Search bar
        let search_entry = SearchEntry::new();
        search_entry.set_placeholder_text(Some("Szukaj plików…"));
        search_entry.set_hexpand(true);
        let search_bar = SearchBar::new();
        search_bar.set_child(Some(&search_entry));
        search_bar.connect_entry(&search_entry);
        search_toggle
            .bind_property("active", &search_bar, "search-mode-enabled")
            .bidirectional()
            .build();

        // File ListView
        let factory = SignalListItemFactory::new();
        factory.connect_setup(|_, obj| {
            let item = obj.downcast_ref::<ListItem>().unwrap();
            let row = GtkBox::new(Orientation::Horizontal, 10);
            row.add_css_class("finder-file-row");
            row.set_margin_top(2);
            row.set_margin_bottom(2);

            let icon = Image::new();
            icon.set_pixel_size(22);
            let name = Label::new(None);
            name.set_xalign(0.0);
            name.set_hexpand(true);
            name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            name.add_css_class("finder-file-name");

            let size = Label::new(None);
            size.set_xalign(1.0);
            size.set_width_chars(9);
            size.add_css_class("finder-file-meta");

            let mtime = Label::new(None);
            mtime.set_xalign(1.0);
            mtime.set_width_chars(12);
            mtime.add_css_class("finder-file-meta");

            row.append(&icon);
            row.append(&name);
            row.append(&size);
            row.append(&mtime);
            item.set_child(Some(&row));
        });
        factory.connect_bind(|_, obj| {
            let item = obj.downcast_ref::<ListItem>().unwrap();
            let Some(info) = item.item().and_then(|i| i.downcast::<gio::FileInfo>().ok()) else {
                return;
            };
            let Some(row) = item.child().and_then(|c| c.downcast::<GtkBox>().ok()) else {
                return;
            };
            let icon = row.first_child().and_then(|w| w.downcast::<Image>().ok());
            let name = icon
                .as_ref()
                .and_then(|w| w.next_sibling())
                .and_then(|w| w.downcast::<Label>().ok());
            let size = name
                .as_ref()
                .and_then(|w| w.next_sibling())
                .and_then(|w| w.downcast::<Label>().ok());
            let mtime = size
                .as_ref()
                .and_then(|w| w.next_sibling())
                .and_then(|w| w.downcast::<Label>().ok());

            if let Some(icon) = icon {
                let rendered = if info_is_dir(&info) {
                    crate::gui::icons::folder_icon(22)
                } else {
                    crate::gui::icons::file_icon(info.content_type().as_deref(), 22)
                };
                icon.set_paintable(rendered.paintable().as_ref());
            }
            if let Some(name) = name {
                name.set_text(&info.display_name());
            }
            if let Some(size) = size {
                size.set_text(&format_size(info.size(), info_is_dir(&info)));
            }
            if let Some(mtime) = mtime {
                mtime.set_text(&format_mtime(&info));
            }
        });

        let list_view = ListView::new(Some(selection.clone()), Some(factory));
        list_view.add_css_class("finder-file-list");
        list_view.set_single_click_activate(false);

        let list_scroll = ScrolledWindow::new();
        list_scroll.set_child(Some(&list_view));
        list_scroll.set_vexpand(true);
        list_scroll.set_hexpand(true);

        let content_box = GtkBox::new(Orientation::Vertical, 0);
        content_box.set_vexpand(true);
        content_box.append(&search_bar);
        content_box.append(&list_scroll);

        // --- Stopka Calcite (.cl-footer) ---
        let bottom_bar = GtkBox::new(Orientation::Vertical, 10);
        bottom_bar.add_css_class("cl-footer");

        let filename_entry: Option<Entry> = if self.save {
            let save_row = GtkBox::new(Orientation::Horizontal, 12);
            let save_lbl = Label::new(Some("Nazwa pliku"));
            save_lbl.add_css_class("finder-save-label");
            let entry = Entry::new();
            entry.add_css_class("cl-field");
            entry.set_hexpand(true);
            entry.set_placeholder_text(Some("bez-nazwy"));
            if let Some(name) = &initial_name {
                entry.set_text(name);
            }
            save_row.append(&save_lbl);
            save_row.append(&entry);
            bottom_bar.append(&save_row);
            Some(entry)
        } else {
            None
        };

        let actions_row = GtkBox::new(Orientation::Horizontal, 10);
        actions_row.set_hexpand(true);

        if !gtk_filters_rc.is_empty() {
            let filter_names: Vec<&str> = offered.iter().map(|f| f.name.as_str()).collect();
            let str_list = StringList::new(&filter_names);
            let dropdown = DropDown::new(Some(str_list), None::<gtk4::Expression>);
            dropdown.set_selected(preselected_idx.unwrap_or(0) as u32);
            let cf = custom_filter.clone();
            let afi = active_filter_idx.clone();
            dropdown.connect_selected_notify(move |dd| {
                afi.set(Some(dd.selected() as usize));
                cf.changed(FilterChange::Different);
            });
            actions_row.append(&dropdown);
        }

        if !self.save && !self.directory {
            let ro_check = CheckButton::with_label(&t!("open_files_read_only"));
            ro_check.add_css_class("finder-ro-check");
            let ro = read_only.clone();
            ro_check.connect_toggled(move |cb| ro.set(cb.is_active()));
            actions_row.append(&ro_check);
        }

        let spacer = GtkBox::new(Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        actions_row.append(&spacer);

        let cancel_btn = Button::with_label(&cancel_label);
        cancel_btn.add_css_class("cl-btn");
        cancel_btn.set_valign(Align::Center);

        let accept_btn = Button::with_label(&accept_label);
        accept_btn.add_css_class("cl-btn");
        accept_btn.add_css_class("primary");
        accept_btn.set_valign(Align::Center);

        actions_row.append(&cancel_btn);
        actions_row.append(&accept_btn);
        bottom_bar.append(&actions_row);

        let main_col = GtkBox::new(Orientation::Vertical, 0);
        main_col.set_hexpand(true);
        main_col.set_vexpand(true);
        main_col.append(&toolbar_handle);
        main_col.append(&content_box);
        main_col.append(&bottom_bar);

        let root_shell = GtkBox::new(Orientation::Horizontal, 0);
        root_shell.append(&side_frame);
        root_shell.append(&main_col);

        window.set_child(Some(&root_shell));

        // --- Navigation helper ---
        let navigate_to: Rc<dyn Fn(PathBuf, bool)> = Rc::new({
            let dir_list = dir_list.clone();
            let current_dir = current_dir.clone();
            let history_back = history_back.clone();
            let history_fwd = history_fwd.clone();
            let back_btn = back_btn.clone();
            let fwd_btn = fwd_btn.clone();
            let up_btn = up_btn.clone();
            let path_entry = path_entry.clone();
            let path_btn_label = path_btn_label.clone();
            let path_stack = path_stack.clone();
            let search_entry = search_entry.clone();
            move |new_path: PathBuf, record_history: bool| {
                if !new_path.is_dir() {
                    return;
                }
                let prev = current_dir.borrow().clone();
                if prev == new_path {
                    return;
                }
                if record_history {
                    history_back.borrow_mut().push(prev);
                    history_fwd.borrow_mut().clear();
                }
                *current_dir.borrow_mut() = new_path.clone();
                dir_list.set_file(Some(&gio::File::for_path(&new_path)));
                let _ = new_path.file_name();
                path_entry.set_text(&new_path.display().to_string());
                path_btn_label.set_text(&format_crumbs(&new_path));
                path_stack.set_visible_child_name("crumbs");
                back_btn.set_sensitive(!history_back.borrow().is_empty());
                fwd_btn.set_sensitive(!history_fwd.borrow().is_empty());
                up_btn.set_sensitive(new_path.parent().is_some());
                if !search_entry.text().is_empty() {
                    search_entry.set_text("");
                }
            }
        });

        // Klikalne pole ścieżki: Enter nawiguje bezpośrednio (obsługuje `~`, kopiowanie i wklejanie).
        {
            let nav = navigate_to.clone();
            let current_dir = current_dir.clone();
            let stack = path_stack.clone();
            path_entry.connect_activate(move |entry| {
                let raw = entry.text().trim().to_owned();
                if raw.is_empty() {
                    stack.set_visible_child_name("crumbs");
                    return;
                }
                let expanded = if raw == "~" {
                    glib::home_dir()
                } else if let Some(rest) = raw.strip_prefix("~/") {
                    glib::home_dir().join(rest)
                } else {
                    PathBuf::from(&raw)
                };
                if expanded.is_dir() {
                    nav(expanded, true);
                } else {
                    entry.set_text(&current_dir.borrow().display().to_string());
                    stack.set_visible_child_name("crumbs");
                }
            });
        }

        // Sidebar selection
        {
            let places = places.clone();
            let nav = navigate_to.clone();
            sidebar_list.connect_row_activated(move |_, row| {
                if let Some(place) = places.get(row.index() as usize) {
                    nav(place.path.clone(), true);
                }
            });
        }

        // Back / Forward / Up
        {
            let history_back = history_back.clone();
            let history_fwd = history_fwd.clone();
            let current_dir = current_dir.clone();
            let nav = navigate_to.clone();
            back_btn.connect_clicked(move |_| {
                if let Some(prev) = history_back.borrow_mut().pop() {
                    history_fwd
                        .borrow_mut()
                        .push(current_dir.borrow().clone());
                    nav(prev, false);
                }
            });
        }
        {
            let history_back = history_back.clone();
            let history_fwd = history_fwd.clone();
            let current_dir = current_dir.clone();
            let nav = navigate_to.clone();
            fwd_btn.connect_clicked(move |_| {
                if let Some(next) = history_fwd.borrow_mut().pop() {
                    history_back
                        .borrow_mut()
                        .push(current_dir.borrow().clone());
                    nav(next, false);
                }
            });
        }
        {
            let current_dir = current_dir.clone();
            let nav = navigate_to.clone();
            up_btn.connect_clicked(move |_| {
                if let Some(parent) = current_dir.borrow().parent().map(PathBuf::from) {
                    nav(parent, true);
                }
            });
        }

        // Hidden files & Search
        {
            let sh = show_hidden.clone();
            let cf = custom_filter.clone();
            hidden_toggle.connect_toggled(move |tb| {
                sh.set(tb.is_active());
                cf.changed(FilterChange::Different);
            });
        }
        {
            let sq = search_query.clone();
            let cf = custom_filter.clone();
            search_entry.connect_search_changed(move |se| {
                *sq.borrow_mut() = se.text().to_string();
                cf.changed(FilterChange::Different);
            });
        }

        // New folder popover
        {
            let current_dir = current_dir.clone();
            let nav = navigate_to.clone();
            let dir_list = dir_list.clone();
            let window_ref = window.clone();
            new_folder_btn.connect_clicked(move |btn| {
                let pop = Popover::new();
                pop.set_parent(btn);
                let box_ = GtkBox::new(Orientation::Vertical, 8);
                box_.set_margin_top(10);
                box_.set_margin_bottom(10);
                box_.set_margin_start(10);
                box_.set_margin_end(10);
                let title_lbl = Label::new(Some("New Folder"));
                title_lbl.set_xalign(0.0);
                title_lbl.add_css_class("heading");
                let entry = Entry::new();
                entry.set_placeholder_text(Some("Folder name"));
                entry.set_width_chars(24);
                let create_btn = Button::with_label("Create");
                create_btn.add_css_class("suggested-action");
                box_.append(&title_lbl);
                box_.append(&entry);
                box_.append(&create_btn);
                pop.set_child(Some(&box_));

                let do_create = {
                    let current_dir = current_dir.clone();
                    let nav = nav.clone();
                    let dir_list = dir_list.clone();
                    let pop = pop.clone();
                    let entry = entry.clone();
                    let window_ref = window_ref.clone();
                    move || {
                        let name = entry.text().trim().to_owned();
                        pop.popdown();
                        if name.is_empty() || name.contains('/') {
                            return;
                        }
                        let target = current_dir.borrow().join(&name);
                        if let Err(err) = fs::create_dir(&target) {
                            let alert = adw::AlertDialog::new(
                                Some("Could not create folder"),
                                Some(&err.to_string()),
                            );
                            alert.add_response("ok", "OK");
                            alert.present(Some(&window_ref));
                        } else {
                            dir_list.set_file(Some(&gio::File::for_path(&*current_dir.borrow())));
                            nav(target, true);
                        }
                    }
                };
                let dc1 = do_create.clone();
                create_btn.connect_clicked(move |_| dc1());
                entry.connect_activate(move |_| do_create());
                pop.popup();
                entry.grab_focus();
            });
        }

        // Completion helper
        let complete = Rc::new({
            let finished = finished.clone();
            let send = send.clone();
            let done_tx = done_tx.clone();
            let window = window.clone();
            let selection = selection.clone();
            let sort_model = sort_model.clone();
            let current_dir = current_dir.clone();
            let filename_entry = filename_entry.clone();
            let read_only = read_only.clone();
            let active_filter_idx = active_filter_idx.clone();
            let offered = offered.clone();
            let configured_choices = self.choices.take();
            let app_id = self.app_id.clone();
            let is_save = self.save;
            let is_dir = self.directory;
            move |accepted: bool| {
                if finished.replace(true) {
                    return;
                }
                let res = if !accepted {
                    Err(UiError::Rejected)
                } else {
                    let mut uris: Vec<String> = Vec::new();
                    if is_save {
                        let name = filename_entry
                            .as_ref()
                            .map(|e| e.text().trim().to_owned())
                            .unwrap_or_default();
                        if !name.is_empty() {
                            let path = current_dir.borrow().join(name);
                            uris.push(gio::File::for_path(path).uri().into());
                        }
                    } else {
                        let bitset = selection.selection();
                        for idx in 0..bitset.size() {
                            let pos = bitset.nth(idx as u32);
                            if let Some(info) = sort_model
                                .item(pos)
                                .and_then(|o| o.downcast::<gio::FileInfo>().ok())
                                && (is_dir || !info_is_dir(&info))
                                && let Some(file) = info_file(&info)
                            {
                                uris.push(file.uri().into());
                            }
                        }
                        if uris.is_empty() && is_dir {
                            uris.push(gio::File::for_path(&*current_dir.borrow()).uri().into());
                        }
                    }

                    if uris.is_empty() {
                        Err(UiError::Rejected)
                    } else {
                        add_recent(&app_id, &uris);
                        let filter = active_filter_idx
                            .get()
                            .and_then(|i| offered.get(i))
                            .cloned();
                        let final_choices = configured_choices.as_ref().map(|cfgs| {
                            cfgs.iter()
                                .map(|c| FinalChoice {
                                    id: c.id.clone(),
                                    variant_id: c.default.clone(),
                                })
                                .collect()
                        });
                        Ok(FileChooserResult {
                            uris,
                            current_filter: filter,
                            final_choices,
                            writeable: if is_save || is_dir {
                                true
                            } else {
                                !read_only.get()
                            },
                        })
                    }
                };
                let _ = send.dispatch(res);
                window.close();
                let _ = done_tx.try_send(());
            }
        });

        // Selection change updates Save entry & Accept sensitivity
        {
            let filename_entry = filename_entry.clone();
            let sort_model = sort_model.clone();
            let accept_btn = accept_btn.clone();
            let is_save = self.save;
            let is_dir = self.directory;
            selection.connect_selection_changed(move |sel, _, _| {
                let bitset = sel.selection();
                if is_save {
                    if let Some(entry) = &filename_entry
                        && bitset.size() > 0
                        && let Some(info) = sort_model
                            .item(bitset.nth(0))
                            .and_then(|o| o.downcast::<gio::FileInfo>().ok())
                        && !info_is_dir(&info)
                    {
                        entry.set_text(&info.display_name());
                    }
                } else if !is_dir {
                    let mut has_file = false;
                    for i in 0..bitset.size() {
                        if let Some(info) = sort_model
                            .item(bitset.nth(i as u32))
                            .and_then(|o| o.downcast::<gio::FileInfo>().ok())
                            && !info_is_dir(&info)
                        {
                            has_file = true;
                            break;
                        }
                    }
                    accept_btn.set_sensitive(has_file);
                }
            });
        }

        if let Some(entry) = &filename_entry {
            accept_btn.set_sensitive(!entry.text().trim().is_empty());
            let accept_btn = accept_btn.clone();
            entry.connect_changed(move |e| {
                accept_btn.set_sensitive(!e.text().trim().is_empty());
            });
            let c = complete.clone();
            entry.connect_activate(move |_| c(true));
        } else if !self.directory {
            accept_btn.set_sensitive(false);
        }

        // Double-click / Enter on list row
        {
            let sort_model = sort_model.clone();
            let nav = navigate_to.clone();
            let complete = complete.clone();
            let filename_entry = filename_entry.clone();
            let is_save = self.save;
            list_view.connect_activate(move |_, pos| {
                let Some(info) = sort_model
                    .item(pos)
                    .and_then(|o| o.downcast::<gio::FileInfo>().ok())
                else {
                    return;
                };
                if info_is_dir(&info) {
                    if let Some(path) = info_file(&info).and_then(|f| f.path()) {
                        nav(path, true);
                    }
                } else {
                    if is_save && let Some(entry) = &filename_entry {
                        entry.set_text(&info.display_name());
                    }
                    complete(true);
                }
            });
        }

        // Buttons & Window close
        {
            let c = complete.clone();
            accept_btn.connect_clicked(move |_| c(true));
        }
        {
            let c = complete.clone();
            cancel_btn.connect_clicked(move |_| c(false));
        }
        {
            let c = complete.clone();
            window.connect_close_request(move |_| {
                c(false);
                glib::Propagation::Proceed
            });
        }

        // Keyboard shortcuts
        let key_ctrl = EventControllerKey::new();
        {
            let c = complete.clone();
            let search_toggle = search_toggle.clone();
            let search_entry = search_entry.clone();
            let path_entry = path_entry.clone();
            let path_stack = path_stack.clone();
            let hidden_toggle = hidden_toggle.clone();
            let current_dir = current_dir.clone();
            let nav = navigate_to.clone();
            key_ctrl.connect_key_pressed(move |_, key, _, mods| {
                if key == gdk::Key::Escape {
                    if path_stack.visible_child_name().as_deref() == Some("edit") {
                        path_entry.set_text(&current_dir.borrow().display().to_string());
                        path_stack.set_visible_child_name("crumbs");
                        return glib::Propagation::Stop;
                    }
                    c(false);
                    return glib::Propagation::Stop;
                }
                if mods.contains(gdk::ModifierType::CONTROL_MASK) && (key == gdk::Key::l || key == gdk::Key::L) {
                    path_entry.set_text(&current_dir.borrow().display().to_string());
                    path_stack.set_visible_child_name("edit");
                    path_entry.grab_focus();
                    path_entry.select_region(0, -1);
                    return glib::Propagation::Stop;
                }
                if mods.contains(gdk::ModifierType::CONTROL_MASK) && key == gdk::Key::f {
                    search_toggle.set_active(true);
                    search_entry.grab_focus();
                    return glib::Propagation::Stop;
                }
                if mods.contains(gdk::ModifierType::CONTROL_MASK) && key == gdk::Key::h {
                    hidden_toggle.set_active(!hidden_toggle.is_active());
                    return glib::Propagation::Stop;
                }
                if mods.contains(gdk::ModifierType::ALT_MASK)
                    && key == gdk::Key::Up
                    && let Some(parent) = current_dir.borrow().parent().map(PathBuf::from)
                {
                    nav(parent, true);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
        }
        window.add_controller(key_ctrl);

        crate::gui::windowing::external_window::setup_window(
            &window,
            &self.parent_window,
            self.activation_token.as_deref(),
        );

        window.present();
        if let Some(entry) = &filename_entry {
            entry.grab_focus();
        }

        // Keep sorter updated if needed
        let _ = sorter.changed(SorterChange::Different);

        context.spawn_local(async move {
            tokio::select! {
                _ = done_rx.recv() => {}
                _ = close_on_close => {}
            }
            if window.is_visible() {
                window.close();
            }
            glib::timeout_future(Duration::from_secs(2)).await;
            window.destroy();
        });
    }
}

fn map_filter(f: &Filter) -> FileFilter {
    let gf = FileFilter::new();
    gf.set_name(Some(&f.name));
    for kind in &f.elements {
        match kind {
            FilterKind::Glob(g) => gf.add_pattern(g),
            FilterKind::Mime(m) => gf.add_mime_type(m),
        }
    }
    gf
}

fn add_recent(app_id: &str, uris: &[String]) {
    let manager = RecentManager::default();
    for uri in uris {
        manager.add_full(
            uri,
            &RecentData::new(
                None,
                None,
                "application/octet-stream",
                app_id,
                "false",
                &[],
                false,
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem;

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn filter_kind_is_two_words_plus_tag() {
        assert_eq!(mem::size_of::<FilterKind>(), 32);
    }

    #[test]
    fn effective_filters_borrows_the_caller_list_and_preselects_by_name() {
        let filters = vec![
            Filter {
                name: "Images".into(),
                elements: vec![FilterKind::Glob("*.png".into())],
            },
            Filter {
                name: "Audio".into(),
                elements: vec![FilterKind::Mime("audio/*".into())],
            },
        ];
        let current = Filter {
            name: "Audio".into(),
            elements: vec![FilterKind::Mime("audio/*".into())],
        };
        let (offered, selected) = effective_filters(Some(&filters), Some(&current));
        assert!(matches!(offered, Cow::Borrowed(_)));
        assert!(ptr::eq(offered.as_ref().as_ptr(), filters.as_ptr()));
        assert_eq!(selected, Some(1));
    }

    #[test]
    fn effective_filters_falls_back_to_current_filter_when_list_is_empty() {
        let current = Filter {
            name: "Only".into(),
            elements: vec![FilterKind::Glob("*.txt".into())],
        };
        let (offered, selected) = effective_filters(Some(black_box(&[])), Some(&current));
        assert_eq!(offered.as_ref(), &[current.clone()]);
        assert_eq!(selected, Some(0));
    }

    #[test]
    fn effective_filters_none_none_is_empty() {
        let (offered, selected) = effective_filters(None, None);
        assert!(offered.is_empty());
        assert_eq!(selected, None);
    }
}
