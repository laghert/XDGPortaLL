//! Wiersze listy, kafle siatki, miniatury i panel podglądu.

use {
    super::{
        state::SortKey,
        thumbnailer::{COORDINATOR, GeneratedThumbnails, ThumbnailCancel},
    },
    crate::gui::icons::{file_icon, folder_icon},
    gtk4::{
        Align, Box as GtkBox, Image, Justification, Label, ListItem, Orientation,
        SignalListItemFactory, gio, glib, pango, prelude::*,
    },
    std::{
        cell::RefCell,
        cmp::Ordering,
        collections::HashMap,
        path::{Path, PathBuf},
        rc::Rc,
    },
    tokio::sync::mpsc,
};

pub fn is_dir(info: &gio::FileInfo) -> bool {
    info.file_type() == gio::FileType::Directory
}

pub fn file_of(info: &gio::FileInfo) -> Option<gio::File> {
    info.attribute_object("standard::file")
        .and_then(|o| o.downcast::<gio::File>().ok())
}

pub fn format_size(size: i64) -> String {
    glib::format_size(size.max(0) as u64).to_string()
}

pub fn format_mtime(info: &gio::FileInfo) -> String {
    let Some(dt) = info
        .modification_date_time()
        .and_then(|d| d.to_local().ok())
    else {
        return String::new();
    };
    let format = |f: &str| dt.format(f).map(|s| s.to_string()).unwrap_or_default();
    if let Ok(now) = glib::DateTime::now_local() {
        if now.ymd() == dt.ymd() {
            return format("Dziś, %H:%M");
        }
        if now.add_days(-1).is_ok_and(|y| y.ymd() == dt.ymd()) {
            return format("Wczoraj, %H:%M");
        }
    }
    format("%d.%m.%Y")
}

/// „1 element”, „3 elementy”, „12 elementów”.
pub fn plural(n: u32, one: &str, few: &str, many: &str) -> String {
    let word = if n == 1 {
        one
    } else if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) {
        few
    } else {
        many
    };
    format!("{n} {word}")
}

/// Porządek listy: foldery zawsze na górze, dalej według wybranej kolumny.
pub fn compare(a: &gio::FileInfo, b: &gio::FileInfo, key: SortKey, ascending: bool) -> Ordering {
    let folders = is_dir(b).cmp(&is_dir(a));
    if folders != Ordering::Equal {
        return folders;
    }
    let by_name = || {
        a.display_name()
            .to_lowercase()
            .cmp(&b.display_name().to_lowercase())
    };
    let order = match key {
        SortKey::Name => by_name(),
        SortKey::Size if is_dir(a) => by_name(),
        SortKey::Size => a.size().cmp(&b.size()).then_with(by_name),
        SortKey::Modified => {
            let time = |i: &gio::FileInfo| i.modification_date_time().map(|d| d.to_unix());
            time(a).cmp(&time(b)).then_with(by_name)
        }
    };
    if ascending { order } else { order.reverse() }
}

fn wants_thumbnail(content_type: &str) -> bool {
    content_type.starts_with("image/")
        || content_type.starts_with("video/")
        || content_type == "application/pdf"
}

type Ready = (PathBuf, GeneratedThumbnails);

/// Miniatury: kolejkuje je i podmienia ikony, gdy są gotowe.
#[derive(Clone)]
pub struct Thumbnails {
    cancel: ThumbnailCancel,
    tx: mpsc::UnboundedSender<Ready>,
    ready: Rc<RefCell<HashMap<PathBuf, GeneratedThumbnails>>>,
    waiting: Rc<RefCell<Waiting>>,
}

/// Obrazki czekające na miniaturę, każdy z żądanym rozmiarem.
type Waiting = HashMap<PathBuf, Vec<(glib::WeakRef<Image>, i32)>>;

impl Thumbnails {
    pub fn new(context: &glib::MainContext) -> Self {
        let (tx, mut rx) = mpsc::unbounded_channel::<Ready>();
        let this = Self {
            cancel: ThumbnailCancel::new(),
            tx,
            ready: Rc::default(),
            waiting: Rc::default(),
        };
        let ready = this.ready.clone();
        let waiting = this.waiting.clone();
        let cancel = this.cancel.clone();
        context.spawn_local(async move {
            while let Some((path, thumbnails)) = rx.recv().await {
                if cancel.is_cancelled() {
                    break;
                }
                for (image, size) in waiting.borrow_mut().remove(&path).unwrap_or_default() {
                    // Wiersz mógł już zostać użyty dla innego pliku.
                    if let Some(image) = image.upgrade()
                        && image.widget_name() == path.to_string_lossy().as_ref()
                    {
                        show_thumbnail(&image, &thumbnails, size);
                    }
                }
                ready.borrow_mut().insert(path, thumbnails);
            }
        });
        this
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
        // Budzi pętlę odbierającą, żeby się zakończyła.
        let _ = self
            .tx
            .send((PathBuf::new(), GeneratedThumbnails::default()));
    }

    /// Ustawia ikonę pliku, a dla obrazów, filmów i PDF-ów także miniaturę.
    pub fn apply(&self, image: &Image, info: &gio::FileInfo, size: i32) {
        let content_type = info.content_type().unwrap_or_default();
        let icon = if is_dir(info) {
            folder_icon(size)
        } else {
            file_icon(Some(content_type.as_str()), size)
        };
        image.set_paintable(icon.paintable().as_ref());
        image.set_pixel_size(size);

        let path = file_of(info).and_then(|f| f.path());
        image.set_widget_name(
            &path
                .as_deref()
                .map(Path::to_string_lossy)
                .unwrap_or_default(),
        );
        let Some(path) = path else { return };
        if is_dir(info) || !wants_thumbnail(&content_type) {
            return;
        }
        if let Some(found) = self.ready.borrow().get(&path) {
            show_thumbnail(image, found, size);
            return;
        }
        self.waiting
            .borrow_mut()
            .entry(path.clone())
            .or_default()
            .push((image.downgrade(), size));

        let tx = self.tx.clone();
        let key = path.clone();
        COORDINATOR.queue_thumbnail(
            path,
            Some(content_type.to_string()),
            self.cancel.clone(),
            move |thumbnails| {
                let _ = tx.send((key, thumbnails));
            },
        );
    }
}

fn show_thumbnail(image: &Image, thumbnails: &GeneratedThumbnails, size: i32) {
    let best = if size > 64 {
        thumbnails.large.as_ref().or(thumbnails.normal.as_ref())
    } else {
        thumbnails.normal.as_ref().or(thumbnails.large.as_ref())
    };
    if let Some(path) = best {
        image.set_from_file(Some(path));
        image.set_pixel_size(size);
    }
}

/// Wywoływane przy prawym kliknięciu w wiersz: widżet, pozycja na liście, punkt.
pub type ContextClick = Rc<dyn Fn(&GtkBox, u32, f64, f64)>;

fn attach_context(widget: &GtkBox, item: &ListItem, on_context: ContextClick) {
    let click = gtk4::GestureClick::new();
    click.set_button(3);
    let item = item.downgrade();
    let widget_weak = widget.downgrade();
    click.connect_pressed(move |gesture, _, x, y| {
        if let (Some(item), Some(widget)) = (item.upgrade(), widget_weak.upgrade()) {
            gesture.set_state(gtk4::EventSequenceState::Claimed);
            on_context(&widget, item.position(), x, y);
        }
    });
    widget.add_controller(click);
}

fn bound(item: &ListItem) -> Option<(gio::FileInfo, GtkBox)> {
    let info = item.item()?.downcast::<gio::FileInfo>().ok()?;
    let child = item.child()?.downcast::<GtkBox>().ok()?;
    Some((info, child))
}

pub fn list_factory(thumbnails: &Thumbnails, on_context: ContextClick) -> SignalListItemFactory {
    let factory = SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        let row = GtkBox::new(Orientation::Horizontal, 10);
        let icon = Image::new();
        icon.set_size_request(24, 24);
        let name = Label::new(None);
        name.set_xalign(0.0);
        name.set_hexpand(true);
        name.set_ellipsize(pango::EllipsizeMode::Middle);
        name.add_css_class("finder-file-name");
        let size = Label::new(None);
        size.set_xalign(1.0);
        size.set_width_request(72);
        size.set_margin_end(6);
        size.add_css_class("finder-file-meta");
        let mtime = Label::new(None);
        mtime.set_xalign(1.0);
        mtime.set_width_request(112);
        mtime.set_margin_end(6);
        mtime.add_css_class("finder-file-meta");
        row.append(&icon);
        row.append(&name);
        row.append(&size);
        row.append(&mtime);
        attach_context(&row, item, on_context.clone());
        item.set_child(Some(&row));
    });
    let thumbnails = thumbnails.clone();
    factory.connect_bind(move |_, obj| {
        let Some((info, row)) = bound(obj) else {
            return;
        };
        let icon = row.first_child().and_downcast::<Image>();
        let name = icon
            .as_ref()
            .and_then(WidgetExt::next_sibling)
            .and_downcast::<Label>();
        let size = name
            .as_ref()
            .and_then(WidgetExt::next_sibling)
            .and_downcast::<Label>();
        let mtime = size
            .as_ref()
            .and_then(WidgetExt::next_sibling)
            .and_downcast::<Label>();
        if let Some(icon) = icon {
            thumbnails.apply(&icon, &info, 22);
        }
        if let Some(name) = name {
            name.set_text(&info.display_name());
        }
        if let Some(size) = size {
            size.set_text(&if is_dir(&info) {
                "—".to_owned()
            } else {
                format_size(info.size())
            });
        }
        if let Some(mtime) = mtime {
            mtime.set_text(&format_mtime(&info));
        }
    });
    factory
}

pub fn grid_factory(thumbnails: &Thumbnails, on_context: ContextClick) -> SignalListItemFactory {
    let factory = SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        let cell = GtkBox::new(Orientation::Vertical, 6);
        cell.set_size_request(96, -1);
        let icon = Image::new();
        icon.set_size_request(64, 64);
        icon.set_halign(Align::Center);
        let name = Label::new(None);
        name.set_wrap(true);
        name.set_wrap_mode(pango::WrapMode::WordChar);
        name.set_lines(2);
        name.set_ellipsize(pango::EllipsizeMode::Middle);
        name.set_justify(Justification::Center);
        name.set_width_chars(12);
        name.set_max_width_chars(12);
        name.add_css_class("fc-grid-name");
        cell.append(&icon);
        cell.append(&name);
        attach_context(&cell, item, on_context.clone());
        item.set_child(Some(&cell));
    });
    let thumbnails = thumbnails.clone();
    factory.connect_bind(move |_, obj| {
        let Some((info, cell)) = bound(obj) else {
            return;
        };
        let icon = cell.first_child().and_downcast::<Image>();
        let name = icon
            .as_ref()
            .and_then(WidgetExt::next_sibling)
            .and_downcast::<Label>();
        if let Some(icon) = icon {
            thumbnails.apply(&icon, &info, 64);
        }
        if let Some(name) = name {
            name.set_text(&info.display_name());
            cell.set_tooltip_text(Some(&info.display_name()));
        }
    });
    factory
}

/// Panel po prawej: duża miniatura i dane zaznaczonego pliku.
#[derive(Clone)]
pub struct Preview {
    pub widget: GtkBox,
    icon: Image,
    name: Label,
    facts: Label,
    thumbnails: Thumbnails,
}

impl Preview {
    pub fn new(thumbnails: &Thumbnails) -> Self {
        let widget = GtkBox::new(Orientation::Vertical, 10);
        widget.add_css_class("fc-preview");
        widget.set_size_request(210, -1);
        widget.set_hexpand(false);

        let icon = Image::new();
        icon.set_halign(Align::Center);
        icon.set_size_request(160, 160);

        let label = |class: &str| {
            let l = Label::new(None);
            l.set_wrap(true);
            l.set_wrap_mode(pango::WrapMode::WordChar);
            l.set_justify(Justification::Center);
            l.set_max_width_chars(22);
            l.add_css_class(class);
            l
        };
        let name = label("cl-name");
        name.set_lines(3);
        name.set_ellipsize(pango::EllipsizeMode::Middle);
        let facts = label("cl-dim");

        widget.append(&icon);
        widget.append(&name);
        widget.append(&facts);

        Self {
            widget,
            icon,
            name,
            facts,
            thumbnails: thumbnails.clone(),
        }
    }

    pub fn show(&self, info: Option<&gio::FileInfo>) {
        let Some(info) = info else {
            self.icon.set_paintable(gtk4::gdk::Paintable::NONE);
            self.icon.set_widget_name("");
            self.name.set_text("");
            self.facts.set_text("Zaznacz plik, żeby zobaczyć podgląd.");
            return;
        };
        self.thumbnails.apply(&self.icon, info, 160);
        self.name.set_text(&info.display_name());

        let mut facts = Vec::new();
        if is_dir(info) {
            facts.push("Folder".to_owned());
            if let Some(count) = file_of(info).and_then(|f| f.path()).and_then(|p| count(&p)) {
                facts.push(plural(count, "element", "elementy", "elementów"));
            }
        } else {
            if let Some(ct) = info.content_type() {
                facts.push(gio::content_type_get_description(&ct).to_string());
            }
            facts.push(format_size(info.size()));
        }
        let time = format_mtime(info);
        if !time.is_empty() {
            facts.push(format!("Zmieniono: {time}"));
        }
        self.facts.set_text(&facts.join("\n"));
    }
}

/// Liczba widocznych elementów; przy ogromnych folderach liczymy do 10 000.
fn count(path: &Path) -> Option<u32> {
    let entries = std::fs::read_dir(path).ok()?;
    Some(
        entries
            .filter_map(Result::ok)
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
            .take(10_000)
            .count() as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(name: &str, dir: bool, size: i64) -> gio::FileInfo {
        let info = gio::FileInfo::new();
        info.set_display_name(name);
        info.set_file_type(if dir {
            gio::FileType::Directory
        } else {
            gio::FileType::Regular
        });
        info.set_size(size);
        info
    }

    #[test]
    fn polish_plurals() {
        let p = |n| plural(n, "element", "elementy", "elementów");
        assert_eq!(p(1), "1 element");
        assert_eq!(p(3), "3 elementy");
        assert_eq!(p(12), "12 elementów");
        assert_eq!(p(22), "22 elementy");
    }

    #[test]
    fn folders_stay_on_top_in_both_directions() {
        let dir = info("z", true, 0);
        let file = info("a", false, 10);
        for ascending in [true, false] {
            assert_eq!(
                compare(&dir, &file, SortKey::Name, ascending),
                Ordering::Less
            );
        }
    }

    #[test]
    fn size_sort_respects_direction() {
        let small = info("b", false, 1);
        let big = info("a", false, 100);
        assert_eq!(compare(&small, &big, SortKey::Size, true), Ordering::Less);
        assert_eq!(
            compare(&small, &big, SortKey::Size, false),
            Ordering::Greater
        );
    }
}
