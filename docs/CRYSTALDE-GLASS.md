# XDGPortaLL — CrystalDE Liquid Glass Integration

**XDGPortaLL** extends `xdg-desktop-portal-gtk4` with native **CrystalDE Liquid Glass** styling, live theme synchronization, and portal service branding (`org.freedesktop.impl.portal.desktop.xdgportall`).

---

## Portal Service & Configuration

Installed portal descriptor (`data/xdgportall.portal`):
- **DBusName**: `org.freedesktop.impl.portal.desktop.xdgportall`
- **Interfaces**: `FileChooser`, `Email`, `Access`, `Account`, `Notification`, `DynamicLauncher`, `Print`, `Inhibit`, `Settings`, `Lockdown`, `AppChooser`, `Usb`, `Clipboard`

Example `~/.config/xdg-desktop-portal/crystalde-portals.conf`:

```ini
[preferred]
default=xdgportall;gtk
```

---

## Live Liquid Glass Theme Reload (`src/gui/theme.rs`)

GTK4 normally loads `~/.config/gtk-4.0/gtk.css` once at process startup. Because portal daemons stay resident across theme changes, `XDGPortaLL` watches:

1. `~/.config/gtk-4.0/gtk.css` via GIO `FileMonitor` and updates a dedicated `CssProvider` in place (`USER + 1` slot).
2. `~/.config/crystalde/config.toml` (`CrystalThemeConfig`: light/dark polarity, accent hex color, icon theme, glass `tint_alpha`, and `border_radius`).

When the user switches themes or accents in `crystal-settings`, open and future portal dialogs (`FileChooser`, `AppChooser`, `Print`, `Usb`, `Account`, `Access`, `DynamicLauncher`) repaint immediately without restarting `xdg-desktop-portal`.

---

## FileChooser Enhancements (`src/portals/file_chooser/gui.rs`)

- Upgraded CrystalDE Liquid Glass dialog chrome and responsive layout.
- Asynchronous thumbnail generation (`src/portals/file_chooser/thumbnailer.rs`).
- Wayland parent window handling (`src/gui/windowing/external_window.rs`) ensuring native transient placement under `llwm` / Wayfire.
