//! Dyski i partycje prosto z UDisks2.
//!
//! `GVolumeMonitor` bez pakietu gvfs nie widzi niepodłączonych dysków, a udisks2
//! jest w systemie zawsze, więc pytamy go sami przez szynę systemową.

use {
    gtk4::{gio, gio::prelude::*, glib, glib::variant::ObjectPath},
    std::{
        collections::HashMap,
        ffi::OsString,
        os::unix::ffi::OsStringExt,
        path::{Path, PathBuf},
    },
};

const SERVICE: &str = "org.freedesktop.UDisks2";
const ROOT: &str = "/org/freedesktop/UDisks2";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";

type Properties = HashMap<String, glib::Variant>;
type Objects = HashMap<ObjectPath, HashMap<String, Properties>>;

/// Partycja, którą warto pokazać w panelu bocznym.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disk {
    object: String,
    drive: Option<String>,
    pub name: String,
    pub mount_point: Option<PathBuf>,
    /// Pendrive, karta, dysk USB.
    pub removable: bool,
    ejectable: bool,
}

/// Czy to kawałek samego systemu, którego nie ma sensu pokazywać.
fn is_system_mount(path: &Path) -> bool {
    path == Path::new("/")
        || ["/boot", "/var", "/sysroot", "/usr", "/etc", "/efi"]
            .iter()
            .any(|p| path.starts_with(p))
}

/// Partycje rozruchowe, zarezerwowane i naprawcze Windows.
fn is_service_partition(kind: &str) -> bool {
    matches!(
        kind.to_ascii_lowercase().as_str(),
        "c12a7328-f81f-11d2-ba4b-00a0c93ec93b"
            | "e3c9e316-0b5c-4db8-817d-f92df00215ae"
            | "de94bba4-06d1-4d40-a16a-bfd50179d6ac"
            | "bc13c2ff-59e6-4262-a352-b275fd6f7172"
            | "21686148-6449-6e6f-744e-656564454649"
            | "0xef"
            | "0x27"
    )
}

fn get<T: glib::variant::FromVariant>(
    interfaces: &HashMap<String, Properties>,
    interface: &str,
    key: &str,
) -> Option<T> {
    interfaces.get(interface)?.get(key)?.get()
}

fn path_from_bytes(mut bytes: Vec<u8>) -> PathBuf {
    if bytes.last() == Some(&0) {
        bytes.pop();
    }
    PathBuf::from(OsString::from_vec(bytes))
}

fn disks_from(objects: &Objects) -> Vec<Disk> {
    const BLOCK: &str = "org.freedesktop.UDisks2.Block";
    const PARTITION: &str = "org.freedesktop.UDisks2.Partition";
    const DRIVE: &str = "org.freedesktop.UDisks2.Drive";

    let mut out: Vec<(Vec<u8>, Disk)> = Vec::new();
    for (object, interfaces) in objects {
        if !interfaces.contains_key(FILESYSTEM) || !interfaces.contains_key(BLOCK) {
            continue;
        }
        if get::<bool>(interfaces, BLOCK, "HintIgnore") == Some(true) {
            continue;
        }
        let mounts: Vec<PathBuf> = get::<Vec<Vec<u8>>>(interfaces, FILESYSTEM, "MountPoints")
            .unwrap_or_default()
            .into_iter()
            .map(path_from_bytes)
            .collect();
        if mounts.iter().any(|m| is_system_mount(m)) {
            continue;
        }
        let mount_point = mounts.into_iter().next();
        if mount_point.is_none()
            && get::<String>(interfaces, PARTITION, "Type")
                .is_some_and(|t| is_service_partition(&t))
        {
            continue;
        }

        let drive = get::<ObjectPath>(interfaces, BLOCK, "Drive")
            .map(|d| d.as_str().to_owned())
            .filter(|d| d != "/");
        // Bez dysku to pętla (snap, obraz) albo urządzenie wirtualne.
        let Some(drive_props) = drive.as_ref().and_then(|d| {
            objects
                .iter()
                .find(|(path, _)| path.as_str() == d)
                .map(|(_, i)| i)
        }) else {
            continue;
        };
        let removable = get::<bool>(drive_props, DRIVE, "Removable") == Some(true)
            || get::<String>(drive_props, DRIVE, "ConnectionBus").as_deref() == Some("usb");

        let size = get::<u64>(interfaces, BLOCK, "Size").unwrap_or_default();
        let name = [
            get::<String>(interfaces, BLOCK, "HintName"),
            get::<String>(interfaces, BLOCK, "IdLabel"),
        ]
        .into_iter()
        .flatten()
        .find(|n| !n.is_empty())
        .unwrap_or_else(|| format!("Dysk {}", glib::format_size(size)));

        out.push((
            get::<Vec<u8>>(interfaces, BLOCK, "Device").unwrap_or_default(),
            Disk {
                object: object.as_str().to_owned(),
                ejectable: get::<bool>(drive_props, DRIVE, "Ejectable") == Some(true),
                drive,
                name,
                mount_point,
                removable,
            },
        ));
    }
    // Kolejność jak w systemie (/dev/nvme0n1p1, …), żeby lista nie skakała.
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.into_iter().map(|(_, disk)| disk).collect()
}

/// Połączenie z szyną systemową; `None` np. w kontenerze bez niej.
pub fn bus() -> Option<gio::DBusConnection> {
    gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).ok()
}

pub fn list(bus: &gio::DBusConnection, done: impl FnOnce(Vec<Disk>) + 'static) {
    bus.call(
        Some(SERVICE),
        ROOT,
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        None,
        None,
        gio::DBusCallFlags::NONE,
        5_000,
        gio::Cancellable::NONE,
        move |reply| match reply {
            Ok(reply) => match reply.child_value(0).get::<Objects>() {
                Some(objects) => done(disks_from(&objects)),
                None => tracing::warn!("Nieoczekiwana odpowiedź UDisks2"),
            },
            Err(err) => tracing::debug!(%err, "UDisks2 niedostępne"),
        },
    );
}

/// Wywołuje `changed`, kiedy dyski się pojawiają, znikają albo są (od)łączane.
pub fn watch(bus: &gio::DBusConnection, changed: impl Fn() + 'static) -> gio::SignalSubscription {
    bus.subscribe_to_signal(
        Some(SERVICE),
        None,
        None,
        None,
        None,
        gio::DBusSignalFlags::NONE,
        move |_| changed(),
    )
}

fn call(
    bus: &gio::DBusConnection,
    object: &str,
    interface: &str,
    method: &str,
    done: impl FnOnce(Result<glib::Variant, glib::Error>) + 'static,
) {
    let options = HashMap::<String, glib::Variant>::new();
    bus.call(
        Some(SERVICE),
        object,
        interface,
        method,
        Some(&(options,).to_variant()),
        None,
        // Pozwala polkitowi zapytać o hasło, jeśli dysk tego wymaga.
        gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
        120_000,
        gio::Cancellable::NONE,
        done,
    );
}

pub fn mount(
    bus: &gio::DBusConnection,
    disk: &Disk,
    done: impl FnOnce(Result<PathBuf, glib::Error>) + 'static,
) {
    call(bus, &disk.object, FILESYSTEM, "Mount", move |reply| {
        done(reply.map(|r| {
            r.child_value(0)
                .get::<String>()
                .map(PathBuf::from)
                .unwrap_or_default()
        }));
    });
}

/// Odłącza partycję, a pendrive dodatkowo wysuwa.
pub fn unmount(
    bus: &gio::DBusConnection,
    disk: &Disk,
    done: impl FnOnce(Result<(), glib::Error>) + 'static,
) {
    let connection = bus.clone();
    let drive = disk
        .drive
        .clone()
        .filter(|_| disk.removable && disk.ejectable);
    call(
        bus,
        &disk.object,
        FILESYSTEM,
        "Unmount",
        move |reply| match reply {
            Err(err) => done(Err(err)),
            Ok(_) => match drive {
                // Na dysku z kilkoma partycjami wysunięcie może się nie udać; odłączenie wystarczy.
                Some(drive) => call(
                    &connection,
                    &drive,
                    "org.freedesktop.UDisks2.Drive",
                    "Eject",
                    move |_| done(Ok(())),
                ),
                None => done(Ok(())),
            },
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_mounts_are_hidden_but_user_disks_are_not() {
        for path in ["/", "/var/home", "/var/swap", "/boot/efi", "/sysroot"] {
            assert!(is_system_mount(Path::new(path)), "{path}");
        }
        for path in ["/run/media/a/Dane", "/mnt/dane", "/media/x"] {
            assert!(!is_system_mount(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn efi_and_recovery_partitions_are_service_ones() {
        assert!(is_service_partition("C12A7328-F81F-11D2-BA4B-00A0C93EC93B"));
        assert!(is_service_partition("de94bba4-06d1-4d40-a16a-bfd50179d6ac"));
        assert!(!is_service_partition(
            "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7"
        ));
    }

    #[test]
    fn nul_terminated_mount_points_become_paths() {
        assert_eq!(
            path_from_bytes(b"/mnt/x\0".to_vec()),
            PathBuf::from("/mnt/x")
        );
    }
}
