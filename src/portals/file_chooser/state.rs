//! To, co okno wyboru pliku pamięta między uruchomieniami: wygląd listy,
//! ostatni folder każdego programu i zakładki użytkownika.

use {
    gtk4::{gio, gio::prelude::FileExt, glib},
    std::{
        fs, io,
        path::{Path, PathBuf},
    },
};

/// Po czym sortowana jest lista plików.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Modified,
}

impl SortKey {
    fn id(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Size => "size",
            Self::Modified => "modified",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewState {
    pub grid: bool,
    pub sort: SortKey,
    pub ascending: bool,
    pub hidden: bool,
    pub preview: bool,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            grid: false,
            sort: SortKey::Name,
            ascending: true,
            hidden: false,
            preview: false,
        }
    }
}

impl ViewState {
    pub fn parse(text: &str) -> Self {
        let mut state = Self::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let on = value == "1";
            match key {
                "grid" => state.grid = on,
                "hidden" => state.hidden = on,
                "preview" => state.preview = on,
                "ascending" => state.ascending = on,
                "sort" => {
                    state.sort = match value {
                        "size" => SortKey::Size,
                        "modified" => SortKey::Modified,
                        _ => SortKey::Name,
                    }
                }
                _ => {}
            }
        }
        state
    }

    pub fn serialize(&self) -> String {
        format!(
            "grid={}\nsort={}\nascending={}\nhidden={}\npreview={}\n",
            u8::from(self.grid),
            self.sort.id(),
            u8::from(self.ascending),
            u8::from(self.hidden),
            u8::from(self.preview),
        )
    }

    pub fn load() -> Self {
        fs::read_to_string(state_dir().join("widok"))
            .map(|t| Self::parse(&t))
            .unwrap_or_default()
    }

    pub fn save(&self) {
        write_state("widok", &self.serialize());
    }
}

fn state_dir() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| glib::home_dir().join(".local/state"))
        .join("xdgportall")
}

fn write_state(name: &str, contents: &str) {
    let dir = state_dir();
    let result = fs::create_dir_all(&dir).and_then(|()| fs::write(dir.join(name), contents));
    if let Err(err) = result {
        tracing::debug!(%err, name, "Nie udało się zapisać stanu okna wyboru pliku");
    }
}

/// Linie `program<TAB>folder`; nowy wpis zastępuje stary, najnowsze na końcu.
fn upsert_dir(contents: &str, app_id: &str, dir: &str) -> String {
    let mut lines: Vec<&str> = contents
        .lines()
        .filter(|l| l.split_once('\t').is_some_and(|(app, _)| app != app_id))
        .collect();
    let entry = format!("{app_id}\t{dir}");
    lines.push(&entry);
    let skip = lines.len().saturating_sub(64);
    lines[skip..].join("\n") + "\n"
}

/// Folder, w którym ten program ostatnio coś wybrał.
pub fn last_dir(app_id: &str) -> Option<PathBuf> {
    if app_id.is_empty() {
        return None;
    }
    let contents = fs::read_to_string(state_dir().join("foldery")).ok()?;
    contents
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .find(|(app, _)| *app == app_id)
        .map(|(_, dir)| PathBuf::from(dir))
        .filter(|p| p.is_dir())
}

pub fn remember_dir(app_id: &str, dir: &Path) {
    let Some(dir) = dir.to_str() else { return };
    if app_id.is_empty() || app_id.contains(['\t', '\n']) || dir.contains(['\t', '\n']) {
        return;
    }
    let old = fs::read_to_string(state_dir().join("foldery")).unwrap_or_default();
    write_state("foldery", &upsert_dir(&old, app_id, dir));
}

/// Zakładka z `~/.config/gtk-3.0/bookmarks` (wspólna z LFiles i programami GTK).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    pub path: PathBuf,
    pub label: String,
}

fn bookmarks_path() -> PathBuf {
    glib::user_config_dir().join("gtk-3.0/bookmarks")
}

fn bookmark_path_of(line: &str) -> Option<PathBuf> {
    let uri = line.split_whitespace().next()?;
    gio::File::for_uri(uri).path()
}

pub fn parse_bookmarks(contents: &str) -> Vec<Bookmark> {
    contents
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let path = bookmark_path_of(line)?;
            let label = line
                .split_once(' ')
                .map(|(_, l)| l.trim())
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_else(|| path.display().to_string());
            Some(Bookmark { path, label })
        })
        .collect()
}

pub fn bookmarks() -> Vec<Bookmark> {
    fs::read_to_string(bookmarks_path())
        .map(|c| parse_bookmarks(&c))
        .unwrap_or_default()
}

fn write_bookmarks(edit: impl FnOnce(&mut Vec<String>)) -> io::Result<()> {
    let file = bookmarks_path();
    let mut lines: Vec<String> = match fs::read_to_string(&file) {
        Ok(c) => c.lines().map(str::to_owned).collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    edit(&mut lines);
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut out = lines.join("\n");
    out.push('\n');
    fs::write(file, out)
}

pub fn add_bookmark(path: &Path) -> io::Result<()> {
    let uri = gio::File::for_path(path).uri();
    write_bookmarks(|lines| {
        if !lines
            .iter()
            .any(|l| bookmark_path_of(l).as_deref() == Some(path))
        {
            lines.push(uri.to_string());
        }
    })
}

pub fn remove_bookmark(path: &Path) -> io::Result<()> {
    write_bookmarks(|lines| lines.retain(|l| bookmark_path_of(l).as_deref() != Some(path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_state_survives_a_round_trip() {
        let state = ViewState {
            grid: true,
            sort: SortKey::Modified,
            ascending: false,
            hidden: true,
            preview: true,
        };
        assert_eq!(ViewState::parse(&state.serialize()), state);
    }

    #[test]
    fn broken_view_state_falls_back_to_defaults() {
        assert_eq!(ViewState::parse("śmieci\nsort=xyz"), ViewState::default());
    }

    #[test]
    fn a_new_folder_replaces_the_old_one_for_the_same_app() {
        let out = upsert_dir("a\t/x\nb\t/y\n", "a", "/z");
        assert_eq!(out, "b\t/y\na\t/z\n");
    }

    #[test]
    fn bookmarks_keep_custom_labels_and_decode_uris() {
        let list = parse_bookmarks("file:///tmp/moje%20pliki\nfile:///srv Serwer\nsmb://h/u\n");
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].label, "moje pliki");
        assert_eq!(list[1].label, "Serwer");
    }
}
