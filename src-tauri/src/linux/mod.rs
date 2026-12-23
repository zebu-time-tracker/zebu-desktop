//! What Linux needs that macOS and Windows answer with one system call each.
//!
//! There is no single Linux desktop: how long the person has been idle, which
//! window is in front and who may own a system-wide hotkey are each answered by
//! a different interface on GNOME, KDE Plasma, the wlroots family (Sway,
//! Hyprland, niri…) and plain X11. Each file here picks the one the session
//! offers and says plainly when there is none.
//!
//! - `mod.rs`: what has to be right before GTK starts, and which session this is
//! - `idle.rs`: seconds since the last input
//! - `focus.rs`: the window in front, for the Focus tab
//! - `hotkeys.rs`: system-wide hotkeys through the desktop portal (Wayland)

pub mod focus;
pub mod hotkeys;
pub mod idle;
pub mod updates;

use std::future::Future;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;
use zbus::Connection;

pub type BusError = Box<dyn std::error::Error + Send + Sync>;

/// Set on the copy of the app that `prepare` started, so it does it once.
const PREPARED: &str = "ZEBU_LINUX_PREPARED";

/// Runs before anything touches GTK, WebKit or D-Bus.
///
/// Two things have to be settled by then:
///
/// - **X11 for our own windows.** The popover hangs from the panel, stays on
///   top and is placed beside Insights; a Wayland client may do none of that,
///   an X11 one may. The AppImage already asks for it, the .deb and .rpm did
///   not. Someone who sets GDK_BACKEND themselves keeps their choice.
/// - **The system's libwayland-client in the AppImage** (board #177: a blank
///   white window). The AppImage carries the build machine's copy, and the
///   system's graphics driver, which it cannot carry, is linked against the
///   system's. The older copy wins, EGL refuses the display it makes, WebKit
///   aborts and nothing is ever painted. Loading the system's copy first is
///   what cures it, and only the dynamic linker can do that, so the app starts
///   itself once more with it named.
pub fn prepare() {
    if std::env::var_os("GDK_BACKEND").is_none() && std::env::var_os("DISPLAY").is_some() {
        std::env::set_var("GDK_BACKEND", "x11");
    }
    if std::env::var_os("APPDIR").is_none() || std::env::var_os(PREPARED).is_some() {
        return;
    }
    let Some(library) = system_library("libwayland-client.so.0") else { return };
    let preload = match std::env::var("LD_PRELOAD") {
        Ok(already) if !already.is_empty() => format!("{}:{already}", library.display()),
        _ => library.display().to_string(),
    };
    let Ok(me) = std::env::current_exe() else { return };
    // exec only comes back when it failed; carrying on is then the old behaviour
    let _ = Command::new(me).args(std::env::args_os().skip(1)).env(PREPARED, "1").env("LD_PRELOAD", preload).exec();
}

/// The system's own copy of a 64-bit library, where the distributions keep it.
fn system_library(name: &str) -> Option<PathBuf> {
    let multiarch = format!("/usr/lib/{}-linux-gnu", std::env::consts::ARCH);
    ["/usr/lib64", multiarch.as_str(), "/lib64", "/usr/lib"]
        .iter()
        .map(|dir| Path::new(dir).join(name))
        .find(|path| is_64_bit_elf(path))
}

/// Fedora keeps 32-bit libraries in /usr/lib, where Arch keeps the 64-bit ones.
fn is_64_bit_elf(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 5];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && head == [0x7f, b'E', b'L', b'F', 2]
}

/// A system program, run without what the AppImage put in the environment for
/// itself: its GSettings schemas and GIO modules would answer for the system's.
pub fn system_command(program: &str) -> Command {
    let mut command = Command::new(program);
    for name in ["LD_PRELOAD", "LD_LIBRARY_PATH", "GSETTINGS_SCHEMA_DIR", "GIO_EXTRA_MODULES", "GTK_PATH", "GTK_EXE_PREFIX"] {
        command.env_remove(name);
    }
    command
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Desktop {
    Gnome,
    Kde,
    Other,
}

/// `XDG_CURRENT_DESKTOP` is a list, most specific first: "ubuntu:GNOME", "KDE".
fn desktop_from(list: &str) -> Desktop {
    let mut names = list.split(':').map(str::trim);
    if names.clone().any(|n| n.eq_ignore_ascii_case("gnome")) {
        Desktop::Gnome
    } else if names.any(|n| n.eq_ignore_ascii_case("kde")) {
        Desktop::Kde
    } else {
        Desktop::Other
    }
}

pub fn desktop() -> Desktop {
    desktop_from(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())
}

pub fn on_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty())
}

// ---- D-Bus -----------------------------------------------------------------

/// The session bus work runs on its own small runtime: it is asked for from
/// plain threads and from GTK's, and must hold up neither for long.
fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("zebu-dbus")
            .enable_all()
            .build()
            .expect("a runtime for the session bus")
    })
}

/// Run `work` and wait for it, but never longer than two seconds.
pub fn wait<T: Send + 'static>(work: impl Future<Output = Result<T, BusError>> + Send + 'static) -> Option<T> {
    let (tell, told) = std::sync::mpsc::sync_channel(1);
    runtime().spawn(async move {
        let _ = tell.send(work.await);
    });
    told.recv_timeout(Duration::from_secs(2)).ok()?.ok()
}

pub fn spawn(work: impl Future<Output = ()> + Send + 'static) {
    runtime().spawn(work);
}

pub async fn session_bus() -> Result<Connection, BusError> {
    static BUS: tokio::sync::OnceCell<Connection> = tokio::sync::OnceCell::const_new();
    Ok(BUS.get_or_try_init(Connection::session).await?.clone())
}

/// Whether anything draws tray icons here. GNOME does not without an
/// extension, and an app that lives in the tray would then start and show
/// nothing at all.
pub fn has_tray() -> bool {
    wait(async {
        let bus = session_bus().await?;
        let reply = bus
            .call_method(
                Some("org.kde.StatusNotifierWatcher"),
                "/StatusNotifierWatcher",
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &("org.kde.StatusNotifierWatcher", "IsStatusNotifierHostRegistered"),
            )
            .await?;
        let value: zbus::OwnedVariant = reply.body().deserialize()?;
        Ok(bool::try_from(value).unwrap_or(false))
    })
    .unwrap_or(false)
}

/// How to start this copy from a terminal or from a desktop's own shortcut settings.
pub fn launch_command() -> String {
    std::env::var("APPIMAGE")
        .ok()
        .or_else(|| std::env::current_exe().ok().map(|p| p.display().to_string()))
        .map(|path| if path == "/usr/bin/zebu-desktop" { "zebu-desktop".into() } else { path })
        .map(|path| if path.contains(' ') { format!("\"{path}\"") } else { path })
        .unwrap_or_else(|| "zebu-desktop".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_is_read_from_a_list() {
        assert_eq!(desktop_from("ubuntu:GNOME"), Desktop::Gnome);
        assert_eq!(desktop_from("GNOME"), Desktop::Gnome);
        assert_eq!(desktop_from("KDE"), Desktop::Kde);
        assert_eq!(desktop_from("sway"), Desktop::Other);
        assert_eq!(desktop_from(""), Desktop::Other);
    }

    #[test]
    fn only_a_64_bit_library_is_preloaded() {
        let dir = std::env::temp_dir().join(format!("zebu-elf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, bytes: &[u8]| {
            std::fs::write(dir.join(name), bytes).unwrap();
            dir.join(name)
        };
        assert!(is_64_bit_elf(&file("64", b"\x7fELF\x02rest")));
        assert!(!is_64_bit_elf(&file("32", b"\x7fELF\x01rest")));
        assert!(!is_64_bit_elf(&file("script", b"GROUP ( x )")));
        assert!(!is_64_bit_elf(&dir.join("missing")));
        let _ = std::fs::remove_dir_all(dir);
    }
}
