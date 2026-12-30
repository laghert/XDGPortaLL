//! Wykrywanie kontenera źródłowego (Distrobox / Podman) na podstawie nadawcy D-Bus.

use zbus::{Connection, fdo::DBusProxy, names::BusName};

/// Próbuje odczytać nazwę kontenera (np. `lpm-deb`) ze zmiennych środowiskowych procesu.
pub fn parse_container_from_environ(bytes: &[u8]) -> Option<String> {
    for entry in bytes.split(|&b| b == 0) {
        let Ok(s) = std::str::from_utf8(entry) else {
            continue;
        };
        if let Some(val) = s
            .strip_prefix("CONTAINER_ID=")
            .or_else(|| s.strip_prefix("DISTROBOX_CONTAINER_NAME="))
        {
            let clean = val.trim();
            if is_valid_name(clean) {
                return Some(clean.to_string());
            }
        }
    }
    None
}

/// Próbuje rozpoznać identyfikator lub nazwę kontenera z `/proc/<pid>/cgroup`.
pub fn parse_container_from_cgroup(cgroup: &str) -> Option<String> {
    for line in cgroup.lines() {
        if let Some(idx) = line.find("libpod-") {
            let rest = &line[idx + "libpod-".len()..];
            let id = rest
                .split(['.', '/', ':'])
                .next()
                .unwrap_or("")
                .trim();
            if id.len() >= 12 && id.chars().all(|c| c.is_ascii_hexdigit()) {
                return Some(id[..12].to_string());
            }
        }
    }
    None
}

fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// Zwraca czytelną nazwę kontenera dla podanego PID-u (lub `None`, gdy to proces hosta).
pub fn container_for_pid(pid: u32) -> Option<String> {
    let environ_path = format!("/proc/{pid}/environ");
    if let Ok(bytes) = std::fs::read(environ_path)
        && let Some(name) = parse_container_from_environ(&bytes)
    {
        return Some(name);
    }
    let cgroup_path = format!("/proc/{pid}/cgroup");
    if let Ok(text) = std::fs::read_to_string(cgroup_path) {
        return parse_container_from_cgroup(&text);
    }
    None
}

/// Pobiera PID nadawcy D-Bus i zwraca nazwę jego kontenera, jeśli wywołanie pochodzi z Distrobox/Podman.
pub async fn resolve_container(conn: &Connection, sender: &str) -> Option<String> {
    let bus_name = BusName::try_from(sender).ok()?;
    let proxy = DBusProxy::new(conn).await.ok()?;
    let pid = proxy.get_connection_unix_process_id(bus_name).await.ok()?;
    container_for_pid(pid)
}

/// Dokleja czytelny prefiks kontenera do tekstu dialogu (po polsku).
pub fn label_subtitle(container: Option<&str>, subtitle: String) -> String {
    let Some(name) = container else {
        return subtitle;
    };
    let badge = format!("Kontener: {name}");
    if subtitle.trim().is_empty() {
        badge
    } else {
        format!("{badge} · {subtitle}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_container_id_from_environ() {
        let env = b"PATH=/usr/bin\0CONTAINER_ID=lpm-deb\0HOME=/home/user\0";
        assert_eq!(parse_container_from_environ(env).as_deref(), Some("lpm-deb"));
        let bad = b"CONTAINER_ID=../evil\0";
        assert!(parse_container_from_environ(bad).is_none());
    }

    #[test]
    fn parses_libpod_id_from_cgroup() {
        let cg = "0::/user.slice/user-1000.slice/user@1000.service/user.slice/libpod-abcdef0123456789.scope/container\n";
        assert_eq!(
            parse_container_from_cgroup(cg).as_deref(),
            Some("abcdef012345")
        );
    }

    #[test]
    fn labels_subtitle_only_when_container_present() {
        assert_eq!(label_subtitle(None, "Dostęp do kamery".into()), "Dostęp do kamery");
        assert_eq!(
            label_subtitle(Some("lpm-rpm"), "Dostęp do kamery".into()),
            "Kontener: lpm-rpm · Dostęp do kamery"
        );
        assert_eq!(label_subtitle(Some("lpm-arch"), String::new()), "Kontener: lpm-arch");
    }
}
