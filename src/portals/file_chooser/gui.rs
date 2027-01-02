use {
    super::{
        sidebar::{Location, Sidebar, show_error},
        state::{self, SortKey, ViewState},
        view::{self, Preview, Thumbnails, file_of, is_dir},
    },
    crate::gui::{
        PortalDispatcher, UiError, UiProxy,
        icons::{ToolbarIcon, toolbar_icon},
    },
    gtk4::{
        Align, Box as GtkBox, Button, CheckButton, CustomFilter, CustomSorter, DirectoryList,
        DropDown, Entry, EventControllerKey, FileFilter, FilterChange, FilterListModel,
        GestureClick, GridView, Label, ListView, MultiSelection, Orientation, Overlay, Popover,
        PropagationPhase, RecentData, RecentManager, Revealer, ScrolledWindow, SearchBar,
        SearchEntry, SelectionModel, SingleSelection, SortListModel, SorterChange, StringList,
        ToggleButton, gdk,
        gio::{self, prelude::*},
        glib::{self, MainContext},
        prelude::*,
    },
    libadwaita as adw,
    libadwaita::prelude::{AdwDialogExt, AlertDialogExt, AlertDialogExtManual},
    rust_i18n::t,
    std::{
        borrow::Cow,
        cell::{Cell, RefCell},
        path::{Path, PathBuf},
        rc::{Rc, Weak},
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

const ATTRIBUTES: &str = "standard::name,standard::display-name,standard::type,standard::size,\
                          standard::is-hidden,standard::content-type,time::modified";
const RECENT_LIMIT: usize = 60;

/// Po czym przefiltrować listę; czytane przez `CustomFilter`.
struct Criteria {
    hidden: Cell<bool>,
    query: RefCell<String>,
    filter: Cell<Option<usize>>,
    filters: Vec<FileFilter>,
    directories_only: bool,
}

impl Criteria {
    fn matches(&self, info: &gio::FileInfo) -> bool {
        let name = info.display_name();
        if !self.hidden.get() && (info.is_hidden() || name.starts_with('.')) {
            return false;
        }
        if self.directories_only && !is_dir(info) {
            return false;
        }
        let query = self.query.borrow();
        if !query.is_empty() && !name.to_lowercase().contains(query.as_str()) {
            return false;
        }
        is_dir(info)
            || self
                .filter
                .get()
                .and_then(|i| self.filters.get(i))
                .is_none_or(|f| f.match_(info))
    }
}

struct Order {
    view: Cell<ViewState>,
    /// W „Ostatnich” domyślnie zostaje kolejność od najnowszego użycia.
    keep: Cell<bool>,
}

enum ChoiceWidget {
    Toggle(CheckButton),
    Pick(DropDown, Vec<String>),
}

struct Browser {
    window: gtk4::Window,
    location: RefCell<Location>,
    back: RefCell<Vec<Location>>,
    forward: RefCell<Vec<Location>>,

    dir_list: DirectoryList,
    recent: gio::ListStore,
    criteria: Rc<Criteria>,
    order: Rc<Order>,
    filter: CustomFilter,
    filter_model: FilterListModel,
    sorter: CustomSorter,
    model: SortListModel,
    selection: SelectionModel,

    sidebar: RefCell<Option<Sidebar>>,
    nav_back: Button,
    nav_forward: Button,
    nav_up: Button,
    path_stack: gtk4::Stack,
    crumbs: GtkBox,
    path_entry: Entry,
    new_folder: Button,
    search_bar: SearchBar,
    search_entry: SearchEntry,
    columns: Vec<(SortKey, &'static str, Button)>,
    views: gtk4::Stack,
    list_view: ListView,
    grid_view: GridView,
    content: GtkBox,
    empty: Label,
    status: Label,
    preview: Preview,
    preview_revealer: Revealer,
    view_buttons: (ToggleButton, ToggleButton),
    hidden_button: ToggleButton,
    preview_button: ToggleButton,

    filename: Option<Entry>,
    choices: Vec<(String, ChoiceWidget)>,
    accept: Button,
    read_only: CheckButton,

    offered: Vec<Filter>,
    save: bool,
    directory: bool,
    app_id: String,
    send: crate::gui::UiDispatcher<Result<FileChooserResult, UiError>>,
    done: mpsc::Sender<()>,
    finished: Cell<bool>,
}

/// Podłącza sygnał tak, żeby widżet nie trzymał okna przy życiu.
fn with<T>(browser: &Rc<Browser>, f: impl Fn(&Rc<Browser>, &T) + 'static) -> impl Fn(&T) + 'static {
    let weak: Weak<Browser> = Rc::downgrade(browser);
    move |widget| {
        if let Some(browser) = weak.upgrade() {
            f(&browser, widget);
        }
    }
}

impl Browser {
    // --- Nawigacja ---------------------------------------------------------

    fn navigate(self: &Rc<Self>, target: Location, record: bool) {
        if let Location::Dir(path) = &target
            && !path.is_dir()
        {
            return;
        }
        let previous = self.location.borrow().clone();
        if previous == target {
            return;
        }
        if record {
            self.back.borrow_mut().push(previous);
            self.forward.borrow_mut().clear();
        }
        *self.location.borrow_mut() = target;
        self.search_entry.set_text("");
        self.search_bar.set_search_mode(false);
        self.selection.unselect_all();
        self.load();
    }

    fn go_dir(self: &Rc<Self>, path: PathBuf) {
        self.navigate(Location::Dir(path), true);
    }

    fn go_back(self: &Rc<Self>) {
        let Some(target) = self.back.borrow_mut().pop() else {
            return;
        };
        self.forward
            .borrow_mut()
            .push(self.location.borrow().clone());
        self.navigate(target, false);
    }

    fn go_forward(self: &Rc<Self>) {
        let Some(target) = self.forward.borrow_mut().pop() else {
            return;
        };
        self.back.borrow_mut().push(self.location.borrow().clone());
        self.navigate(target, false);
    }

    fn go_up(self: &Rc<Self>) {
        if let Some(parent) = self
            .current_dir()
            .and_then(|d| d.parent().map(Path::to_path_buf))
        {
            self.go_dir(parent);
        }
    }

    fn current_dir(&self) -> Option<PathBuf> {
        match &*self.location.borrow() {
            Location::Dir(path) => Some(path.clone()),
            Location::Recent => None,
        }
    }

    /// Wczytuje bieżące miejsce i odświeża wszystko, co je pokazuje.
    fn load(self: &Rc<Self>) {
        let location = self.location.borrow().clone();
        match &location {
            Location::Dir(path) => {
                self.order.keep.set(false);
                self.filter_model.set_model(Some(&self.dir_list));
                self.dir_list.set_file(Some(&gio::File::for_path(path)));
                self.path_entry.set_text(&path.display().to_string());
            }
            Location::Recent => {
                self.order.keep.set(true);
                fill_recent(&self.recent);
                self.filter_model.set_model(Some(&self.recent));
            }
        }
        self.sorter.changed(SorterChange::Different);
        self.path_stack.set_visible_child_name("crumbs");
        self.nav_back.set_sensitive(!self.back.borrow().is_empty());
        self.nav_forward
            .set_sensitive(!self.forward.borrow().is_empty());
        self.nav_up
            .set_sensitive(self.current_dir().is_some_and(|d| d.parent().is_some()));
        self.new_folder.set_sensitive(self.current_dir().is_some());
        if let Some(sidebar) = self.sidebar.borrow().as_ref() {
            sidebar.set_current(&location);
        }
        self.update_crumbs();
        self.update_columns();
        self.update_state();
    }

    /// Po zmianie na dysku, której lista sama nie zauważy.
    fn reload(self: &Rc<Self>) {
        if let Some(dir) = self.current_dir() {
            self.dir_list.set_file(gio::File::NONE);
            self.dir_list.set_file(Some(&gio::File::for_path(dir)));
        } else {
            fill_recent(&self.recent);
        }
    }

    fn update_crumbs(self: &Rc<Self>) {
        while let Some(child) = self.crumbs.first_child() {
            self.crumbs.remove(&child);
        }
        let steps = self
            .current_dir()
            .map(|d| crumb_steps(&d, &glib::home_dir()))
            .unwrap_or_else(|| vec![("Ostatnie".to_owned(), None)]);
        let count = steps.len();
        for (index, (name, path)) in steps.into_iter().enumerate() {
            // Przy głębokich ścieżkach zostaje początek i dwa ostatnie poziomy.
            if count > 4 && index > 0 && index < count - 2 {
                if index == 1 {
                    self.crumbs.append(&crumb_separator());
                    let dots = Label::new(Some("…"));
                    dots.add_css_class("cl-dim");
                    self.crumbs.append(&dots);
                }
                continue;
            }
            if index > 0 {
                self.crumbs.append(&crumb_separator());
            }
            let label = Label::new(Some(&name));
            label.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
            label.set_max_width_chars(18);
            let button = Button::new();
            button.set_child(Some(&label));
            button.add_css_class("fc-crumb");
            if index + 1 == count {
                button.add_css_class("current");
            }
            if let Some(path) = path {
                button.connect_clicked(with(self, move |b, _| b.go_dir(path.clone())));
            }
            self.crumbs.append(&button);
        }
    }

    fn edit_path(&self) {
        let dir = self.current_dir().unwrap_or_else(glib::home_dir);
        self.path_entry.set_text(&dir.display().to_string());
        self.path_stack.set_visible_child_name("edit");
        self.path_entry.grab_focus();
        self.path_entry.select_region(0, -1);
    }

    // --- Widok ---------------------------------------------------------------

    fn set_view(&self, change: impl FnOnce(&mut ViewState)) {
        let mut view = self.order.view.get();
        change(&mut view);
        self.order.view.set(view);
        view.save();
    }

    fn sort_by(&self, key: SortKey) {
        let keep = self.order.keep.replace(false);
        self.set_view(|v| {
            if v.sort == key && !keep {
                v.ascending = !v.ascending;
            } else {
                v.sort = key;
                // Przy rozmiarze i dacie najpierw chce się widzieć największe i najnowsze.
                v.ascending = key == SortKey::Name;
            }
        });
        self.sorter.changed(SorterChange::Different);
        self.update_columns();
    }

    fn update_columns(&self) {
        let view = self.order.view.get();
        for (key, title, button) in &self.columns {
            let current = view.sort == *key && !self.order.keep.get();
            if current {
                button.add_css_class("current");
            } else {
                button.remove_css_class("current");
            }
            let arrow = match (current, view.ascending) {
                (false, _) => "",
                (true, true) => "  ↑",
                (true, false) => "  ↓",
            };
            if let Some(label) = button.child().and_downcast::<Label>() {
                label.set_text(&format!("{title}{arrow}"));
            }
        }
    }

    fn apply_view(&self) {
        let view = self.order.view.get();
        self.views
            .set_visible_child_name(if view.grid { "grid" } else { "list" });
        self.preview_revealer.set_reveal_child(view.preview);
    }

    fn selected(&self) -> Vec<gio::FileInfo> {
        let bitset = self.selection.selection();
        (0..bitset.size())
            .filter_map(|i| self.model.item(bitset.nth(i as u32)))
            .filter_map(|o| o.downcast::<gio::FileInfo>().ok())
            .collect()
    }

    /// Przycisk zatwierdzający, pasek stanu, podgląd i napis o pustym folderze.
    fn update_state(&self) {
        let selected = self.selected();
        let in_dir = self.current_dir().is_some();
        self.accept
            .set_sensitive(if let Some(entry) = &self.filename {
                in_dir && !entry.text().trim().is_empty()
            } else if self.directory {
                in_dir || selected.iter().any(is_dir)
            } else {
                selected.iter().any(|i| !is_dir(i))
            });

        let total = self.model.n_items();
        let mut parts = vec![view::plural(total, "element", "elementy", "elementów")];
        if !selected.is_empty() {
            let bytes: i64 = selected
                .iter()
                .filter(|i| !is_dir(i))
                .map(|i| i.size())
                .sum();
            let mut text = format!("zaznaczone: {}", selected.len());
            if bytes > 0 {
                text.push_str(&format!(" ({})", view::format_size(bytes)));
            }
            parts.push(text);
        }
        if let Some(free) = self.current_dir().and_then(|d| free_space(&d)) {
            parts.push(format!("{} wolne", glib::format_size(free)));
        }
        self.status.set_text(&parts.join("  ·  "));

        if self.order.view.get().preview {
            self.preview.show(selected.first());
        }

        let loading = in_dir && self.dir_list.is_loading();
        let error = in_dir.then(|| self.dir_list.error()).flatten();
        let message = if let Some(error) = error {
            Some(format!("Nie można otworzyć folderu\n{error}"))
        } else if total > 0 || loading {
            None
        } else if !self.criteria.query.borrow().is_empty() {
            Some("Nic nie pasuje do wyszukiwania".to_owned())
        } else if in_dir {
            Some("Ten folder jest pusty".to_owned())
        } else {
            Some("Nie ma jeszcze ostatnio używanych plików".to_owned())
        };
        self.empty.set_visible(message.is_some());
        self.empty.set_text(message.as_deref().unwrap_or_default());
    }

    // --- Działania na plikach ------------------------------------------------

    fn activate(self: &Rc<Self>, position: u32) {
        let Some(info) = self
            .model
            .item(position)
            .and_then(|o| o.downcast::<gio::FileInfo>().ok())
        else {
            return;
        };
        if is_dir(&info) {
            if let Some(path) = file_of(&info).and_then(|f| f.path()) {
                self.go_dir(path);
            }
        } else if let Some(entry) = &self.filename {
            entry.set_text(&info.display_name());
            self.accept_clicked();
        } else {
            self.selection.select_item(position, true);
            self.accept_clicked();
        }
    }

    fn accept_clicked(self: &Rc<Self>) {
        if let Some(entry) = &self.filename {
            let name = entry.text().trim().to_owned();
            let Some(dir) = self.current_dir() else {
                return;
            };
            if name.is_empty() {
                return;
            }
            let path = dir.join(&name);
            if path.is_dir() {
                // Nazwa folderu: wejdź do niego, zamiast go nadpisywać.
                self.go_dir(path);
            } else if path.exists() {
                self.confirm_replace(path);
            } else {
                self.finish(Some(vec![gio::File::for_path(path).uri().into()]));
            }
            return;
        }

        let mut uris: Vec<String> = self
            .selected()
            .iter()
            .filter(|i| is_dir(i) == self.directory)
            .filter_map(file_of)
            .map(|f| f.uri().into())
            .collect();
        if uris.is_empty()
            && self.directory
            && let Some(dir) = self.current_dir()
        {
            uris.push(gio::File::for_path(dir).uri().into());
        }
        if !uris.is_empty() {
            self.finish(Some(uris));
        }
    }

    fn confirm_replace(self: &Rc<Self>, path: PathBuf) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let alert = adw::AlertDialog::new(
            Some(&format!("Zastąpić „{name}”?")),
            Some("Taki plik już istnieje. Jego zawartość zostanie nadpisana."),
        );
        alert.add_responses(&[("cancel", "Anuluj"), ("replace", "Zastąp")]);
        alert.set_response_appearance("replace", adw::ResponseAppearance::Destructive);
        alert.set_default_response(Some("cancel"));
        alert.set_close_response("cancel");
        let weak = Rc::downgrade(self);
        alert.connect_response(Some("replace"), move |_, _| {
            if let Some(browser) = weak.upgrade() {
                browser.finish(Some(vec![gio::File::for_path(&path).uri().into()]));
            }
        });
        alert.present(Some(&self.window));
    }

    /// `None` to rezygnacja; odpowiedź idzie do programu dokładnie raz.
    fn finish(self: &Rc<Self>, uris: Option<Vec<String>>) {
        if self.finished.replace(true) {
            return;
        }
        let result = match uris {
            None => Err(UiError::Rejected),
            Some(uris) => {
                add_recent(&self.app_id, &uris);
                if let Some(dir) = self.current_dir() {
                    state::remember_dir(&self.app_id, &dir);
                }
                let choices = (!self.choices.is_empty()).then(|| {
                    self.choices
                        .iter()
                        .map(|(id, widget)| FinalChoice {
                            id: id.clone(),
                            variant_id: match widget {
                                ChoiceWidget::Toggle(check) => check.is_active().to_string(),
                                ChoiceWidget::Pick(list, ids) => ids
                                    .get(list.selected() as usize)
                                    .cloned()
                                    .unwrap_or_default(),
                            },
                        })
                        .collect()
                });
                Ok(FileChooserResult {
                    uris,
                    current_filter: self
                        .criteria
                        .filter
                        .get()
                        .and_then(|i| self.offered.get(i))
                        .cloned(),
                    final_choices: choices,
                    writeable: self.save || self.directory || !self.read_only.is_active(),
                })
            }
        };
        let _ = self.send.dispatch(result);
        self.window.close();
        let _ = self.done.try_send(());
    }

    fn bookmark(self: &Rc<Self>, path: &Path) {
        if let Err(err) = state::add_bookmark(path) {
            show_error(&self.window, "Nie udało się dodać zakładki", &err);
        } else if let Some(sidebar) = self.sidebar.borrow().as_ref() {
            sidebar.rebuild();
        }
    }

    fn create_folder(self: &Rc<Self>, anchor: &impl IsA<gtk4::Widget>) {
        let Some(dir) = self.current_dir() else {
            return;
        };
        let weak = Rc::downgrade(self);
        prompt(anchor, None, "Nowy folder", "", "Utwórz", move |name| {
            let Some(browser) = weak.upgrade() else {
                return;
            };
            let target = dir.join(&name);
            match std::fs::create_dir(&target) {
                Ok(()) => browser.go_dir(target),
                Err(err) => show_error(&browser.window, "Nie udało się utworzyć folderu", &err),
            }
        });
    }

    fn rename(self: &Rc<Self>, info: &gio::FileInfo, at: Option<gdk::Rectangle>) {
        let Some(file) = file_of(info) else { return };
        let weak = Rc::downgrade(self);
        prompt(
            &self.content,
            at,
            "Zmień nazwę",
            &info.display_name(),
            "Zmień",
            move |name| {
                let Some(browser) = weak.upgrade() else {
                    return;
                };
                match file.set_display_name(&name, gio::Cancellable::NONE) {
                    Ok(_) => browser.reload(),
                    Err(err) => show_error(&browser.window, "Nie udało się zmienić nazwy", &err),
                }
            },
        );
    }

    fn trash(self: &Rc<Self>, files: &[gio::File]) {
        for file in files {
            if let Err(err) = file.trash(gio::Cancellable::NONE) {
                show_error(&self.window, "Nie udało się przenieść do kosza", &err);
                break;
            }
        }
        self.reload();
    }

    fn file_menu(self: &Rc<Self>, widget: &GtkBox, position: u32, x: f64, y: f64) {
        let Some(info) = self
            .model
            .item(position)
            .and_then(|o| o.downcast::<gio::FileInfo>().ok())
        else {
            return;
        };
        if !self.selection.is_selected(position) {
            self.selection.select_item(position, true);
        }
        let Some(point) = widget.compute_point(
            &self.content,
            &gtk4::graphene::Point::new(x as f32, y as f32),
        ) else {
            return;
        };
        let at = gdk::Rectangle::new(point.x() as i32, point.y() as i32, 1, 1);
        let path = file_of(&info).and_then(|f| f.path());
        let many = self.selected().len() > 1;

        let mut menu = Menu::default();
        if !many {
            menu.add("Otwórz", with_unit(self, move |b| b.activate(position)));
            if let Some(path) = path.clone().filter(|_| is_dir(&info)) {
                menu.add(
                    "Dodaj do zakładek",
                    with_unit(self, move |b| b.bookmark(&path)),
                );
            }
        }
        if let Some(path) = path.filter(|_| !many) {
            menu.add(
                "Kopiuj ścieżkę",
                with_unit(self, move |b| {
                    b.window.clipboard().set_text(&path.display().to_string());
                }),
            );
        }
        if !many {
            let info = info.clone();
            menu.add(
                "Zmień nazwę…",
                with_unit(self, move |b| b.rename(&info, Some(at))),
            );
        }
        let files: Vec<gio::File> = self.selected().iter().filter_map(file_of).collect();
        menu.add(
            "Przenieś do kosza",
            with_unit(self, move |b| b.trash(&files)),
        );
        menu.popup(&self.content, at);
    }

    fn folder_menu(self: &Rc<Self>, x: f64, y: f64) {
        let Some(dir) = self.current_dir() else {
            return;
        };
        let at = gdk::Rectangle::new(x as i32, y as i32, 1, 1);
        let mut menu = Menu::default();
        menu.add(
            "Nowy folder",
            with_unit(self, move |b| b.create_folder(&b.new_folder)),
        );
        menu.add(
            if self.criteria.hidden.get() {
                "Ukryj ukryte pliki"
            } else {
                "Pokaż ukryte pliki"
            },
            with_unit(self, |b| {
                b.hidden_button.set_active(!b.hidden_button.is_active());
            }),
        );
        menu.add(
            "Dodaj ten folder do zakładek",
            with_unit(self, move |b| b.bookmark(&dir)),
        );
        menu.popup(&self.content, at);
    }

    fn key(self: &Rc<Self>, key: gdk::Key, mods: gdk::ModifierType) -> glib::Propagation {
        let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
        let alt = mods.contains(gdk::ModifierType::ALT_MASK);
        match key.to_lower() {
            gdk::Key::Escape => {
                if self.path_stack.visible_child_name().as_deref() == Some("edit") {
                    self.path_stack.set_visible_child_name("crumbs");
                } else if self.search_bar.is_search_mode() {
                    self.search_entry.set_text("");
                    self.search_bar.set_search_mode(false);
                } else {
                    self.finish(None);
                }
            }
            gdk::Key::l if ctrl => self.edit_path(),
            gdk::Key::f if ctrl => {
                self.search_bar.set_search_mode(true);
                self.search_entry.grab_focus();
            }
            gdk::Key::h if ctrl => self
                .hidden_button
                .set_active(!self.hidden_button.is_active()),
            gdk::Key::i if ctrl => self
                .preview_button
                .set_active(!self.preview_button.is_active()),
            gdk::Key::_1 if ctrl => self.view_buttons.0.set_active(true),
            gdk::Key::_2 if ctrl => self.view_buttons.1.set_active(true),
            gdk::Key::d if ctrl => {
                if let Some(dir) = self.current_dir() {
                    self.bookmark(&dir);
                }
            }
            gdk::Key::n if ctrl && mods.contains(gdk::ModifierType::SHIFT_MASK) => {
                self.create_folder(&self.new_folder);
            }
            gdk::Key::Up if alt => self.go_up(),
            gdk::Key::Left if alt => self.go_back(),
            gdk::Key::Right if alt => self.go_forward(),
            gdk::Key::F5 => self.reload(),
            gdk::Key::F2 => {
                if let Some(info) = self.selected().first() {
                    self.rename(info, None);
                }
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }
}

fn with_unit(browser: &Rc<Browser>, f: impl Fn(&Rc<Browser>) + 'static) -> impl Fn() + 'static {
    let weak = Rc::downgrade(browser);
    move || {
        if let Some(browser) = weak.upgrade() {
            f(&browser);
        }
    }
}

/// Menu pod prawym przyciskiem.
#[derive(Default)]
struct Menu {
    items: Vec<(&'static str, MenuAction)>,
}

type MenuAction = Box<dyn Fn()>;

impl Menu {
    fn add(&mut self, label: &'static str, action: impl Fn() + 'static) {
        self.items.push((label, Box::new(action)));
    }

    fn popup(self, parent: &impl IsA<gtk4::Widget>, at: gdk::Rectangle) {
        let column = GtkBox::new(Orientation::Vertical, 1);
        let popover = Popover::new();
        popover.set_has_arrow(false);
        popover.set_halign(Align::Start);
        for (text, action) in self.items {
            let label = Label::new(Some(text));
            label.set_xalign(0.0);
            let button = Button::new();
            button.set_child(Some(&label));
            button.add_css_class("fc-menu-item");
            let weak = popover.downgrade();
            button.connect_clicked(move |_| {
                if let Some(popover) = weak.upgrade() {
                    popover.popdown();
                }
                action();
            });
            column.append(&button);
        }
        popover.set_child(Some(&column));
        popover.set_parent(parent);
        popover.set_pointing_to(Some(&at));
        popover.connect_closed(unparent_later);
        popover.popup();
    }
}

fn unparent_later(popover: &Popover) {
    let popover = popover.clone();
    glib::idle_add_local_once(move || popover.unparent());
}

/// Małe pole z jednym pytaniem o nazwę.
fn prompt(
    parent: &impl IsA<gtk4::Widget>,
    at: Option<gdk::Rectangle>,
    title: &str,
    initial: &str,
    action: &str,
    done: impl Fn(String) + 'static,
) {
    let popover = Popover::new();
    let column = GtkBox::new(Orientation::Vertical, 8);
    let heading = Label::new(Some(title));
    heading.set_xalign(0.0);
    heading.add_css_class("cl-name");
    let entry = Entry::new();
    entry.set_text(initial);
    entry.set_width_chars(24);
    let button = Button::with_label(action);
    button.add_css_class("cl-btn");
    button.add_css_class("primary");
    column.append(&heading);
    column.append(&entry);
    column.append(&button);
    popover.set_child(Some(&column));
    popover.set_parent(parent);
    if let Some(at) = at {
        popover.set_pointing_to(Some(&at));
    }
    popover.connect_closed(unparent_later);

    let run = {
        let entry = entry.downgrade();
        let popover = popover.downgrade();
        Rc::new(move || {
            let (Some(entry), Some(popover)) = (entry.upgrade(), popover.upgrade()) else {
                return;
            };
            let name = entry.text().trim().to_owned();
            if name.is_empty() || name == "." || name == ".." || name.contains('/') {
                return;
            }
            popover.popdown();
            done(name);
        })
    };
    let activate = run.clone();
    button.connect_clicked(move |_| run());
    entry.connect_activate(move |_| activate());
    popover.popup();
    entry.grab_focus();
    // Zaznacz samą nazwę, bez rozszerzenia.
    let stem = initial
        .rfind('.')
        .filter(|i| *i > 0)
        .map_or(-1, |i| initial[..i].chars().count() as i32);
    entry.select_region(0, stem);
}

/// Kolejne poziomy ścieżki: nazwa i folder, do którego prowadzi.
fn crumb_steps(path: &Path, home: &Path) -> Vec<(String, Option<PathBuf>)> {
    let (mut current, first, rest) = match path.strip_prefix(home) {
        Ok(rest) => (home.to_path_buf(), "Domowy", rest),
        Err(_) => (
            PathBuf::from("/"),
            "Komputer",
            path.strip_prefix("/").unwrap_or(path),
        ),
    };
    let mut steps = vec![(first.to_owned(), Some(current.clone()))];
    for part in rest.components() {
        current.push(part);
        steps.push((
            part.as_os_str().to_string_lossy().into_owned(),
            Some(current.clone()),
        ));
    }
    steps
}

fn crumb_separator() -> Label {
    let separator = Label::new(Some("›"));
    separator.add_css_class("cl-dim");
    separator
}

fn free_space(dir: &Path) -> Option<u64> {
    let info = gio::File::for_path(dir)
        .query_filesystem_info("filesystem::free", gio::Cancellable::NONE)
        .ok()?;
    info.has_attribute("filesystem::free")
        .then(|| info.attribute_uint64("filesystem::free"))
}

fn fill_recent(store: &gio::ListStore) {
    store.remove_all();
    let mut items = RecentManager::default().items();
    items.sort_by_key(|i| std::cmp::Reverse(i.visited().to_unix()));
    let infos: Vec<gio::FileInfo> = items
        .iter()
        .filter_map(|item| {
            let file = gio::File::for_uri(&item.uri());
            if !file.path()?.is_file() {
                return None;
            }
            let info = file
                .query_info(
                    ATTRIBUTES,
                    gio::FileQueryInfoFlags::NONE,
                    gio::Cancellable::NONE,
                )
                .ok()?;
            info.set_attribute_object("standard::file", &file);
            Some(info)
        })
        .take(RECENT_LIMIT)
        .collect();
    store.extend_from_slice(&infos);
}

fn icon_button(icon: ToolbarIcon, is_light: bool, tooltip: &str) -> Button {
    let button = Button::new();
    button.add_css_class("cl-icon");
    button.set_child(Some(&toolbar_icon(icon, is_light, 16)));
    button.set_tooltip_text(Some(tooltip));
    button
}

fn icon_toggle(icon: ToolbarIcon, is_light: bool, tooltip: &str, active: bool) -> ToggleButton {
    let button = ToggleButton::new();
    button.add_css_class("cl-icon");
    button.set_child(Some(&toolbar_icon(icon, is_light, 16)));
    button.set_tooltip_text(Some(tooltip));
    button.set_active(active);
    button
}

fn column_button(title: &'static str, width: Option<i32>) -> Button {
    let label = Label::new(Some(title));
    label.set_xalign(if width.is_some() { 1.0 } else { 0.0 });
    let button = Button::new();
    button.set_child(Some(&label));
    button.add_css_class("fc-column");
    match width {
        Some(width) => button.set_width_request(width + 6),
        None => button.set_hexpand(true),
    }
    button
}

/// Dodatkowe pytania od programu (np. kodowanie znaków).
fn build_choices(choices: Vec<Choice>, into: &GtkBox) -> Vec<(String, ChoiceWidget)> {
    choices
        .into_iter()
        .map(|choice| {
            if choice.variants.is_empty() {
                let check = CheckButton::with_label(&choice.label);
                check.set_active(choice.default == "true");
                into.append(&check);
                return (choice.id, ChoiceWidget::Toggle(check));
            }
            let labels: Vec<&str> = choice.variants.iter().map(|v| v.label.as_str()).collect();
            let list = DropDown::new(Some(StringList::new(&labels)), None::<gtk4::Expression>);
            let selected = choice
                .variants
                .iter()
                .position(|v| v.id == choice.default)
                .unwrap_or(0);
            list.set_selected(selected as u32);
            let row = GtkBox::new(Orientation::Horizontal, 10);
            let label = Label::new(Some(&choice.label));
            label.add_css_class("finder-save-label");
            row.append(&label);
            row.append(&list);
            into.append(&row);
            let ids = choice.variants.into_iter().map(|v| v.id).collect();
            (choice.id, ChoiceWidget::Pick(list, ids))
        })
        .collect()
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
        let accept_label = self.accept_label.take().unwrap_or_else(|| {
            if self.save {
                t!("save_action").to_string()
            } else {
                t!("open_action").to_string()
            }
        });
        let title = if !self.title.is_empty() {
            self.title.clone()
        } else if self.save {
            "Zapisz plik".to_owned()
        } else if self.directory {
            "Wybierz folder".to_owned()
        } else {
            "Otwórz plik".to_owned()
        };

        let initial_dir = self
            .current_folder
            .as_deref()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(|| {
                self.current_filename
                    .as_deref()
                    .and_then(|f| Path::new(f).parent().map(PathBuf::from))
                    .filter(|p| p.is_dir())
            })
            .or_else(|| state::last_dir(&self.app_id))
            .unwrap_or_else(glib::home_dir);
        let initial_name = self.current_name.take().or_else(|| {
            self.current_filename
                .as_deref()
                .and_then(|f| Path::new(f).file_name().and_then(|n| n.to_str()))
                .map(str::to_owned)
        });

        let taken = self.filters.take();
        let (offered, preselected) =
            effective_filters(taken.as_deref(), self.current_filter.as_ref());
        let offered: Vec<Filter> = match offered {
            Cow::Owned(list) => list,
            Cow::Borrowed(_) => taken.unwrap_or_default(),
        };
        let preselected = preselected.or((!offered.is_empty()).then_some(0));

        let saved = ViewState::load();
        let is_light = crate::gui::theme::is_light_theme();

        let window = gtk4::Window::new();
        window.set_title(Some(&title));
        window.set_default_size(900, 580);
        window.set_modal(self.modal);
        window.add_css_class("cl-window");
        window.add_css_class("crystal-portal-dialog");
        window.set_titlebar(Some(&GtkBox::builder().visible(false).build()));

        // --- Model listy ---
        let criteria = Rc::new(Criteria {
            hidden: Cell::new(saved.hidden),
            query: RefCell::default(),
            filter: Cell::new(preselected),
            filters: offered.iter().map(map_filter).collect(),
            directories_only: self.directory,
        });
        let order = Rc::new(Order {
            view: Cell::new(saved),
            keep: Cell::new(false),
        });
        let filter = CustomFilter::new({
            let criteria = criteria.clone();
            move |obj| {
                obj.downcast_ref::<gio::FileInfo>()
                    .is_some_and(|info| criteria.matches(info))
            }
        });
        let sorter = CustomSorter::new({
            let order = order.clone();
            move |a, b| {
                let (Some(a), Some(b)) = (
                    a.downcast_ref::<gio::FileInfo>(),
                    b.downcast_ref::<gio::FileInfo>(),
                ) else {
                    return gtk4::Ordering::Equal;
                };
                if order.keep.get() {
                    return gtk4::Ordering::Equal;
                }
                let view = order.view.get();
                view::compare(a, b, view.sort, view.ascending).into()
            }
        });
        let dir_list = DirectoryList::new(Some(ATTRIBUTES), gio::File::NONE);
        dir_list.set_monitored(true);
        let recent = gio::ListStore::new::<gio::FileInfo>();
        let filter_model = FilterListModel::new(None::<gio::ListModel>, Some(filter.clone()));
        let model = SortListModel::new(Some(filter_model.clone()), Some(sorter.clone()));
        let selection: SelectionModel = if self.multiple && !self.save {
            MultiSelection::new(Some(model.clone())).upcast()
        } else {
            let single = SingleSelection::new(None::<gio::ListModel>);
            single.set_autoselect(false);
            single.set_can_unselect(true);
            single.set_model(Some(&model));
            single.upcast()
        };

        // --- Pasek narzędzi ---
        let nav_back = icon_button(ToolbarIcon::Back, is_light, "Wstecz (Alt+←)");
        let nav_forward = icon_button(ToolbarIcon::Forward, is_light, "Dalej (Alt+→)");
        let nav_up = icon_button(ToolbarIcon::Up, is_light, "Folder wyżej (Alt+↑)");

        let crumbs = GtkBox::new(Orientation::Horizontal, 2);
        crumbs.set_hexpand(true);
        let edit_button = Button::new();
        edit_button.add_css_class("fc-crumb");
        edit_button.set_child(Some(&toolbar_icon(ToolbarIcon::Edit, is_light, 13)));
        edit_button.set_tooltip_text(Some("Wpisz ścieżkę (Ctrl+L)"));
        let crumb_bar = GtkBox::new(Orientation::Horizontal, 2);
        crumb_bar.add_css_class("fc-crumbs");
        crumb_bar.append(&crumbs);
        crumb_bar.append(&edit_button);
        let path_entry = Entry::new();
        path_entry.set_placeholder_text(Some("Ścieżka folderu…"));
        path_entry.add_css_class("finder-path-entry");
        let path_stack = gtk4::Stack::new();
        path_stack.set_hexpand(true);
        path_stack.set_hhomogeneous(false);
        path_stack.add_named(&crumb_bar, Some("crumbs"));
        path_stack.add_named(&path_entry, Some("edit"));

        let search_button = icon_toggle(ToolbarIcon::Search, is_light, "Szukaj (Ctrl+F)", false);
        let list_button = icon_toggle(ToolbarIcon::List, is_light, "Lista (Ctrl+1)", !saved.grid);
        let grid_button = icon_toggle(ToolbarIcon::Grid, is_light, "Siatka (Ctrl+2)", saved.grid);
        grid_button.set_group(Some(&list_button));
        let hidden_button = icon_toggle(
            ToolbarIcon::Eye,
            is_light,
            "Ukryte pliki (Ctrl+H)",
            saved.hidden,
        );
        let preview_button = icon_toggle(
            ToolbarIcon::Info,
            is_light,
            "Podgląd (Ctrl+I)",
            saved.preview,
        );
        let new_folder = icon_button(
            ToolbarIcon::FolderNew,
            is_light,
            "Nowy folder (Ctrl+Shift+N)",
        );

        let toolbar = GtkBox::new(Orientation::Horizontal, 2);
        toolbar.add_css_class("cl-toolbar");
        toolbar.set_margin_bottom(8);
        toolbar.append(&nav_back);
        toolbar.append(&nav_forward);
        toolbar.append(&nav_up);
        path_stack.set_margin_start(4);
        path_stack.set_margin_end(4);
        toolbar.append(&path_stack);
        toolbar.append(&search_button);
        toolbar.append(&list_button);
        toolbar.append(&grid_button);
        toolbar.append(&hidden_button);
        toolbar.append(&preview_button);
        toolbar.append(&new_folder);
        let toolbar_handle = gtk4::WindowHandle::new();
        toolbar_handle.set_child(Some(&toolbar));

        let search_entry = SearchEntry::new();
        search_entry.set_placeholder_text(Some("Szukaj w tym miejscu…"));
        search_entry.set_hexpand(true);
        let search_bar = SearchBar::new();
        search_bar.set_child(Some(&search_entry));
        search_bar.connect_entry(&search_entry);
        search_button
            .bind_property("active", &search_bar, "search-mode-enabled")
            .bidirectional()
            .build();

        let columns = vec![
            (SortKey::Name, "Nazwa", column_button("Nazwa", None)),
            (SortKey::Size, "Rozmiar", column_button("Rozmiar", Some(72))),
            (
                SortKey::Modified,
                "Zmieniono",
                column_button("Zmieniono", Some(112)),
            ),
        ];
        let column_bar = GtkBox::new(Orientation::Horizontal, 10);
        column_bar.add_css_class("fc-columns");
        for (_, _, button) in &columns {
            column_bar.append(button);
        }

        // --- Stopka ---
        let footer = GtkBox::new(Orientation::Vertical, 10);
        footer.add_css_class("cl-footer");
        let filename = self.save.then(|| {
            let row = GtkBox::new(Orientation::Horizontal, 12);
            let label = Label::new(Some("Nazwa pliku"));
            label.add_css_class("finder-save-label");
            let entry = Entry::new();
            entry.set_hexpand(true);
            entry.set_placeholder_text(Some("bez-nazwy"));
            if let Some(name) = &initial_name {
                entry.set_text(name);
            }
            row.append(&label);
            row.append(&entry);
            footer.append(&row);
            entry
        });
        let choice_box = GtkBox::new(Orientation::Horizontal, 18);
        let choices = build_choices(self.choices.take().unwrap_or_default(), &choice_box);
        if !choices.is_empty() {
            footer.append(&choice_box);
        }

        let actions = GtkBox::new(Orientation::Horizontal, 10);
        if !offered.is_empty() {
            let names: Vec<&str> = offered.iter().map(|f| f.name.as_str()).collect();
            let dropdown = DropDown::new(Some(StringList::new(&names)), None::<gtk4::Expression>);
            dropdown.set_selected(preselected.unwrap_or(0) as u32);
            let criteria = criteria.clone();
            let filter = filter.clone();
            dropdown.connect_selected_notify(move |d| {
                criteria.filter.set(Some(d.selected() as usize));
                filter.changed(FilterChange::Different);
            });
            actions.append(&dropdown);
        }
        let read_only = CheckButton::with_label(&t!("open_files_read_only"));
        read_only.add_css_class("finder-ro-check");
        if !self.save && !self.directory {
            actions.append(&read_only);
        }
        let spacer = GtkBox::new(Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        actions.append(&spacer);
        let cancel = Button::with_label(&t!("cancel_action"));
        cancel.add_css_class("cl-btn");
        cancel.set_valign(Align::Center);
        let accept = Button::with_mnemonic(&accept_label);
        accept.add_css_class("cl-btn");
        accept.add_css_class("primary");
        accept.set_valign(Align::Center);
        actions.append(&cancel);
        actions.append(&accept);
        footer.append(&actions);

        // --- Treść ---
        let thumbnails = Thumbnails::new(&context);
        let preview = Preview::new(&thumbnails);
        let preview_revealer = Revealer::new();
        preview_revealer.set_transition_type(gtk4::RevealerTransitionType::SlideLeft);
        preview_revealer.set_child(Some(&preview.widget));

        // Fabryki powstają przed `Browser`, więc menu dostaje go dopiero po utworzeniu.
        let slot: Rc<RefCell<Weak<Browser>>> = Rc::default();
        let on_context: view::ContextClick = {
            let slot = slot.clone();
            Rc::new(move |widget, position, x, y| {
                let browser = slot.borrow().upgrade();
                if let Some(browser) = browser {
                    browser.file_menu(widget, position, x, y);
                }
            })
        };
        let list_view = ListView::new(
            Some(selection.clone()),
            Some(view::list_factory(&thumbnails, on_context.clone())),
        );
        list_view.add_css_class("finder-file-list");
        let grid_view = GridView::new(
            Some(selection.clone()),
            Some(view::grid_factory(&thumbnails, on_context)),
        );
        grid_view.add_css_class("fc-grid");
        grid_view.set_max_columns(12);

        let views = gtk4::Stack::new();
        views.set_vexpand(true);
        views.set_hexpand(true);
        for (name, child) in [
            ("list", list_view.upcast_ref::<gtk4::Widget>()),
            ("grid", grid_view.upcast_ref()),
        ] {
            let scroll = ScrolledWindow::new();
            scroll.set_child(Some(child));
            scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
            views.add_named(&scroll, Some(name));
        }
        let empty = Label::new(None);
        empty.add_css_class("fc-empty");
        empty.set_justify(gtk4::Justification::Center);
        empty.set_wrap(true);
        empty.set_can_target(false);
        let overlay = Overlay::new();
        overlay.set_child(Some(&views));
        overlay.add_overlay(&empty);

        let status = Label::new(None);
        status.set_xalign(0.0);
        status.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        status.add_css_class("fc-status");

        let content = GtkBox::new(Orientation::Vertical, 0);
        content.set_hexpand(true);
        content.append(&search_bar);
        content.append(&column_bar);
        content.append(&overlay);
        content.append(&status);

        let middle = GtkBox::new(Orientation::Horizontal, 0);
        middle.set_vexpand(true);
        middle.append(&content);
        middle.append(&preview_revealer);

        let main_column = GtkBox::new(Orientation::Vertical, 0);
        main_column.set_hexpand(true);
        main_column.append(&toolbar_handle);
        main_column.append(&middle);
        main_column.append(&footer);

        let (done_tx, mut done_rx) = mpsc::channel::<()>(1);
        let browser = Rc::new(Browser {
            window: window.clone(),
            location: RefCell::new(Location::Dir(initial_dir.clone())),
            back: RefCell::default(),
            forward: RefCell::default(),
            dir_list,
            recent,
            criteria,
            order,
            filter,
            filter_model,
            sorter,
            model,
            selection,
            sidebar: RefCell::new(None),
            nav_back,
            nav_forward,
            nav_up,
            path_stack,
            crumbs,
            path_entry,
            new_folder,
            search_bar,
            search_entry,
            columns,
            views,
            list_view,
            grid_view,
            content,
            empty,
            status,
            preview,
            preview_revealer,
            view_buttons: (list_button, grid_button),
            hidden_button,
            preview_button,
            filename,
            choices,
            accept,
            read_only,
            offered,
            save: self.save,
            directory: self.directory,
            app_id: self.app_id.clone(),
            send,
            done: done_tx,
            finished: Cell::new(false),
        });
        *slot.borrow_mut() = Rc::downgrade(&browser);

        // --- Panel boczny ---
        let sidebar = Sidebar::new(
            &window,
            Location::Dir(initial_dir),
            !self.save && !self.directory,
            {
                let slot = slot.clone();
                Rc::new(move |location| {
                    let browser = slot.borrow().upgrade();
                    if let Some(browser) = browser {
                        browser.navigate(location, true);
                    }
                })
            },
        );
        let lights = GtkBox::new(Orientation::Horizontal, 6);
        lights.set_height_request(28);
        lights.append(&crate::gui::dialog::traffic_lights(&window));
        let lights_handle = gtk4::WindowHandle::new();
        lights_handle.set_child(Some(&lights));
        let side = GtkBox::builder()
            .orientation(Orientation::Vertical)
            .width_request(214)
            .hexpand(false)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(8)
            .css_classes(["cl-sidebar"])
            .build();
        side.append(&lights_handle);
        side.append(&sidebar.widget);
        *browser.sidebar.borrow_mut() = Some(sidebar);

        let root = GtkBox::new(Orientation::Horizontal, 0);
        root.append(&side);
        root.append(&main_column);
        window.set_child(Some(&root));

        // --- Sygnały ---
        let b = &browser;
        b.nav_back.connect_clicked(with(b, |b, _| b.go_back()));
        b.nav_forward
            .connect_clicked(with(b, |b, _| b.go_forward()));
        b.nav_up.connect_clicked(with(b, |b, _| b.go_up()));
        edit_button.connect_clicked(with(b, |b, _| b.edit_path()));
        b.new_folder
            .connect_clicked(with(b, |b, button: &Button| b.create_folder(button)));
        b.path_entry.connect_activate(with(b, |b, entry: &Entry| {
            let raw = entry.text().trim().to_owned();
            let path = if raw == "~" {
                glib::home_dir()
            } else if let Some(rest) = raw.strip_prefix("~/") {
                glib::home_dir().join(rest)
            } else {
                PathBuf::from(raw)
            };
            if path.is_dir() {
                b.path_stack.set_visible_child_name("crumbs");
                b.go_dir(path);
            } else {
                entry.add_css_class("error");
            }
        }));
        b.path_entry
            .connect_changed(|entry| entry.remove_css_class("error"));
        for (key, _, button) in &b.columns {
            let key = *key;
            button.connect_clicked(with(b, move |b, _| b.sort_by(key)));
        }
        for (button, grid) in [(&b.view_buttons.0, false), (&b.view_buttons.1, true)] {
            button.connect_toggled(with(b, move |b, button: &ToggleButton| {
                if button.is_active() {
                    b.set_view(|v| v.grid = grid);
                    b.apply_view();
                }
            }));
        }
        b.hidden_button
            .connect_toggled(with(b, |b, button: &ToggleButton| {
                b.criteria.hidden.set(button.is_active());
                b.set_view(|v| v.hidden = button.is_active());
                b.filter.changed(FilterChange::Different);
            }));
        b.preview_button
            .connect_toggled(with(b, |b, button: &ToggleButton| {
                b.set_view(|v| v.preview = button.is_active());
                b.apply_view();
                b.update_state();
            }));
        b.search_entry
            .connect_search_changed(with(b, |b, entry: &SearchEntry| {
                *b.criteria.query.borrow_mut() = entry.text().to_lowercase();
                b.filter.changed(FilterChange::Different);
                b.update_state();
            }));

        b.list_view.connect_activate({
            let run = with(b, |b, position: &u32| b.activate(*position));
            move |_, position| run(&position)
        });
        b.grid_view.connect_activate({
            let run = with(b, |b, position: &u32| b.activate(*position));
            move |_, position| run(&position)
        });
        b.selection.connect_selection_changed({
            let run = with(b, |b, _: &SelectionModel| {
                if let Some(entry) = &b.filename
                    && let Some(info) = b.selected().first()
                    && !is_dir(info)
                {
                    entry.set_text(&info.display_name());
                }
                b.update_state();
            });
            move |selection, _, _| run(selection)
        });
        b.model.connect_items_changed({
            let run = with(b, |b, _: &SortListModel| b.update_state());
            move |model, _, _, _| run(model)
        });
        b.dir_list
            .connect_loading_notify(with(b, |b, _| b.update_state()));
        b.dir_list
            .connect_error_notify(with(b, |b, _| b.update_state()));

        let background = GestureClick::new();
        background.set_button(3);
        background.connect_pressed({
            let run = with(b, |b, point: &(f64, f64)| b.folder_menu(point.0, point.1));
            move |_, _, x, y| run(&(x, y))
        });
        b.content.add_controller(background);

        if let Some(entry) = &b.filename {
            entry.connect_changed(with(b, |b, _| b.update_state()));
            entry.connect_activate(with(b, |b, _| b.accept_clicked()));
        }
        b.accept.connect_clicked(with(b, |b, _| b.accept_clicked()));
        cancel.connect_clicked(with(b, |b, _| b.finish(None)));
        window.connect_close_request({
            let run = with(b, |b, _: &gtk4::Window| b.finish(None));
            move |window| {
                run(window);
                glib::Propagation::Proceed
            }
        });

        let keys = EventControllerKey::new();
        keys.set_propagation_phase(PropagationPhase::Bubble);
        keys.connect_key_pressed({
            let slot = slot.clone();
            move |_, key, _, mods| {
                let browser = slot.borrow().upgrade();
                browser.map_or(glib::Propagation::Proceed, |b| b.key(key, mods))
            }
        });
        window.add_controller(keys);
        // Zwykłe pisanie nad listą otwiera wyszukiwanie.
        b.search_bar.set_key_capture_widget(Some(&window));

        b.apply_view();
        b.load();

        crate::gui::windowing::external_window::setup_window(
            &window,
            &self.parent_window,
            self.activation_token.as_deref(),
        );
        window.present();
        if let Some(entry) = &b.filename {
            entry.grab_focus();
        } else if saved.grid {
            b.grid_view.grab_focus();
        } else {
            b.list_view.grab_focus();
        }

        context.spawn_local(async move {
            tokio::select! {
                _ = done_rx.recv() => {}
                _ = close_on_close => {}
            }
            if window.is_visible() {
                window.close();
            }
            thumbnails.cancel();
            drop(browser);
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
        let (mime, _) = gio::content_type_guess(Some(uri.as_str()), None);
        manager.add_full(
            uri,
            &RecentData::new(None, None, mime.as_str(), app_id, "false", &[], false),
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
        assert_eq!(offered.as_ref(), std::slice::from_ref(&current));
        assert_eq!(selected, Some(0));
    }

    #[test]
    fn effective_filters_none_none_is_empty() {
        let (offered, selected) = effective_filters(None, None);
        assert!(offered.is_empty());
        assert_eq!(selected, None);
    }

    #[test]
    fn crumbs_start_at_home_when_inside_it() {
        let steps = crumb_steps(Path::new("/home/a/Obrazy/x"), Path::new("/home/a"));
        let names: Vec<&str> = steps.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["Domowy", "Obrazy", "x"]);
        assert_eq!(steps[1].1.as_deref(), Some(Path::new("/home/a/Obrazy")));
    }

    #[test]
    fn crumbs_outside_home_start_at_the_computer() {
        let steps = crumb_steps(Path::new("/usr/share"), Path::new("/home/a"));
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].0, "Komputer");
    }
}
