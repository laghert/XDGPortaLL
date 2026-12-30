use {
    super::{
        wayland::set_wayland_parent, window_identifier::WindowIdentifier, x11::set_x11_parent,
    },
    gdk4_wayland::WaylandDisplay,
    gdk4_x11::X11Display,
    gtk4::{
        Widget, Window, gdk,
        prelude::{Cast, GtkWindowExt, IsA, WidgetExt},
    },
};

/// Configures the window to act as a proper dialog for the requesting application.
///
/// This method handles:
/// 1. Setting the `activation_token` to guarantee focus transfer if provided.
/// 2. Establishing a modal `transient` parent relationship via Wayland or X11 backends.
///
/// Note: This method must be called **before** the widget is realized if the window
/// display needs to be changed (e.g., for the XWayland fallback).
pub fn setup_window<W: IsA<Window> + IsA<Widget>>(
    window: &W,
    parent_handle: &str,
    activation_token: Option<&str>,
) {
    attach_wayfire_raise_on_map(window);

    if let Some(token) = activation_token {
        window.set_startup_id(token);
    }

    if parent_handle.is_empty() {
        return;
    }

    let Some(identifier) = WindowIdentifier::parse(parent_handle) else {
        tracing::debug!(
            parent_handle,
            "Invalid parent window handle; dialog will be unparented"
        );
        return;
    };

    let Some(default_display) = gdk::Display::default() else {
        tracing::warn!("No default display found for window setup");
        return;
    };
    let is_wayland_display = default_display.downcast_ref::<WaylandDisplay>().is_some();
    let is_x11_display = default_display.downcast_ref::<X11Display>().is_some();

    match identifier {
        WindowIdentifier::Wayland(handle) => {
            if is_wayland_display {
                // Ustawiaj transient parent także na Wayfire/llwm: kompozytor
                // raportuje go w `list-views`, więc shell może przypisać dialog
                // do aplikacji, która go otworzyła. Robimy to po zmapowaniu,
                // bo wcześniej kompozytor nie ma jeszcze obiektu view rodzica.
                window.realize();
                let pending = std::cell::Cell::new(true);
                window.connect_map(move |w| {
                    if pending.replace(false) {
                        set_wayland_parent(w.upcast_ref::<Widget>(), &handle);
                    }
                });
            } else {
                tracing::debug!(
                    "Wayland parent handle provided but portal is not running on Wayland."
                );
            }
        }
        WindowIdentifier::X11(xid) => {
            if is_x11_display {
                window.realize();
                set_x11_parent(window.upcast_ref::<Widget>(), xid);
            } else if is_wayland_display {
                // Don't move the dialog to an X11 display: GTK's global Wayland
                // input context would get the X11 display on focus-in and crash.
                // Leave the dialog on Wayland, unparented.
                tracing::debug!(
                    "X11 parent handle provided while the portal runs on Wayland; keeping the dialog on Wayland"
                );
            } else {
                tracing::debug!("X11 parent handle provided but portal backend is unsupported.");
            }
        }
    }
}

fn attach_wayfire_raise_on_map<W: IsA<Widget>>(window: &W) {
    window.connect_map(|_| {
        for delay_ms in [30_u64, 120_u64] {
            gtk4::glib::timeout_add_local_once(
                std::time::Duration::from_millis(delay_ms),
                || {
                    std::thread::spawn(raise_xdgportall_in_wayfire);
                },
            );
        }
    });
}

fn wayfire_socket_path() -> Option<std::path::PathBuf> {
    if let Ok(sock) = std::env::var("WAYFIRE_SOCKET")
        && !sock.is_empty()
    {
        return Some(std::path::PathBuf::from(sock));
    }
    let runtime = std::env::var("XDG_RUNTIME_DIR").ok()?;
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-1".to_owned());
    let candidate = std::path::PathBuf::from(runtime).join(format!("wayfire-{display}-.socket"));
    candidate.exists().then_some(candidate)
}

fn wayfire_ipc_call(sock_path: &std::path::Path, payload: &str) -> Option<String> {
    use std::io::{Read, Write};
    let mut stream = std::os::unix::net::UnixStream::connect(sock_path).ok()?;
    let bytes = payload.as_bytes();
    let len = (bytes.len() as u32).to_le_bytes();
    stream.write_all(&len).ok()?;
    stream.write_all(bytes).ok()?;
    let mut hdr = [0u8; 4];
    stream.read_exact(&mut hdr).ok()?;
    let resp_len = u32::from_le_bytes(hdr) as usize;
    if resp_len > 4 * 1024 * 1024 {
        return None;
    }
    let mut buf = vec![0u8; resp_len];
    stream.read_exact(&mut buf).ok()?;
    String::from_utf8(buf).ok()
}

fn extract_xdgportall_view_ids(json: &str) -> Vec<u64> {
    let mut ids = Vec::new();
    let mut depth = 0_i32;
    let mut in_str = false;
    let mut escape = false;
    let mut obj_start = None;

    for (idx, ch) in json.char_indices() {
        if in_str {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' => {
                if depth == 0 {
                    obj_start = Some(idx);
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0
                    && let Some(start) = obj_start.take()
                {
                    let obj = &json[start..=idx];
                    if (obj.contains("\"app-id\":\"XDGPortaLL\"")
                        || obj.contains("\"app-id\": \"XDGPortaLL\""))
                        && let Some(id_pos) = obj.find("\"id\"")
                    {
                        let after = &obj[id_pos + 4..];
                        if let Some(c) = after.find(':') {
                            let num_str: String = after[c + 1..]
                                .trim_start()
                                .chars()
                                .take_while(|d| d.is_ascii_digit())
                                .collect();
                            if let Ok(id) = num_str.parse::<u64>() {
                                ids.push(id);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    ids
}

fn raise_xdgportall_in_wayfire() {
    let Some(sock) = wayfire_socket_path() else {
        tracing::warn!("Wayfire socket not found");
        return;
    };
    let Some(views_json) = wayfire_ipc_call(&sock, r#"{"method":"window-rules/list-views"}"#)
    else {
        tracing::warn!(?sock, "Failed to query Wayfire list-views");
        return;
    };
    let ids = extract_xdgportall_view_ids(&views_json);
    tracing::info!(?ids, "Raising XDGPortaLL views in Wayfire");
    for id in ids {
        let r1 = wayfire_ipc_call(
            &sock,
            &format!(r#"{{"method":"wm-actions/set-always-on-top","data":{{"id":{id},"state":true}}}}"#),
        );
        let r2 = wayfire_ipc_call(
            &sock,
            &format!(r#"{{"method":"wm-actions/bring-to-front","data":{{"id":{id}}}}}"#),
        );
        let r3 = wayfire_ipc_call(
            &sock,
            &format!(r#"{{"method":"window-rules/focus-view","data":{{"id":{id}}}}}"#),
        );
        tracing::info!(id, ?r1, ?r2, ?r3, "Wayfire IPC raise result");
    }
}
