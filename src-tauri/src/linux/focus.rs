//! The window in front, for the Focus tab (see src/focus.rs for the rules:
//! opt-in, stored on this computer, never sent).
//!
//! - X11: the window manager publishes it.
//! - Sway, Hyprland, niri, COSMIC…: `wlr_foreign_toplevel_management`.
//! - KDE Plasma: a KWin script that reports to us, loaded while tracking is on.
//! - GNOME: no app may ask. A small Shell extension reports to us; the person
//!   installs it from the Focus settings, the way macOS asks for Accessibility.
//!
//! The two that report do it to `work.zebu.desktop.Focus` on the session bus,
//! a name this app holds only while tracking is on, so nothing is told to
//! anyone while it is off.

use super::Desktop;
use crate::focus::Sample;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use wayland_client::protocol::wl_registry;
use wayland_client::{event_created_child, Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{zwlr_foreign_toplevel_handle_v1 as handle_v1, zwlr_foreign_toplevel_manager_v1 as manager_v1};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    X11,
    Wlroots,
    Kwin,
    Gnome,
    None,
}

fn source() -> Source {
    static SOURCE: OnceLock<Source> = OnceLock::new();
    *SOURCE.get_or_init(|| {
        if !super::on_wayland() {
            return Source::X11;
        }
        match super::desktop() {
            Desktop::Gnome if gnome_version().is_some_and(|v| v >= OLDEST_GNOME) => Source::Gnome,
            Desktop::Gnome => Source::None,
            Desktop::Kde => Source::Kwin,
            Desktop::Other if has_toplevels() => Source::Wlroots,
            Desktop::Other => Source::None,
        }
    })
}

/// What stands between the Focus tab and the window in front, as the frontend
/// words it: "ok", "extension" (GNOME: not installed yet), "relogin" (GNOME:
/// installed, and only read when the person next logs in) or "unsupported".
pub fn access() -> &'static str {
    match source() {
        Source::None => "unsupported",
        Source::Gnome => extension_access(extension_state(), extension_dir().is_some_and(|d| d.join("extension.js").exists())),
        _ => "ok",
    }
}

/// The window in front, as last heard.
static FRONT: Mutex<Option<Sample>> = Mutex::new(None);

fn set_front(sample: Option<Sample>) {
    if let Ok(mut front) = FRONT.lock() {
        *front = sample;
    }
}

pub fn frontmost() -> Option<Sample> {
    match source() {
        Source::X11 => x11_front(),
        Source::None => None,
        _ => FRONT.lock().ok()?.clone(),
    }
}

/// Focus tracking was turned on or off.
pub fn set_enabled(on: bool) {
    static ON: AtomicBool = AtomicBool::new(false);
    if ON.swap(on, Ordering::SeqCst) == on {
        return;
    }
    match source() {
        Source::Wlroots if on => watch_toplevels(),
        Source::Wlroots => WATCHING.store(false, Ordering::SeqCst),
        Source::Gnome | Source::Kwin => super::spawn(async move {
            // one switch at a time, and the last one wins
            static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
            let _turn = TURN.lock().await;
            let on = ON.load(Ordering::SeqCst);
            if let Err(error) = listen(on).await {
                eprintln!("focus: {error}");
            }
        }),
        _ => {}
    }
    if !on {
        set_front(None);
    }
}

// ---- reports over D-Bus (GNOME, KDE) -----------------------------------------

const BUS_NAME: &str = "work.zebu.desktop.Focus";
const BUS_PATH: &str = "/work/zebu/desktop/Focus";

struct Reports;

#[zbus::interface(name = "work.zebu.desktop.Focus")]
impl Reports {
    fn report(&self, app: &str, title: &str) {
        set_front((!app.is_empty()).then(|| Sample {
            // GNOME sends the app's name, KWin the id of its launcher
            app: if source() == Source::Kwin { app_name(app) } else { app.to_string() },
            title: Some(title.to_string()),
        }));
    }
}

async fn listen(on: bool) -> Result<(), super::BusError> {
    let bus = super::session_bus().await?;
    if source() == Source::Kwin {
        let _ = bus
            .call_method(Some("org.kde.KWin"), "/Scripting", Some("org.kde.kwin.Scripting"), "unloadScript", &(KWIN_SCRIPT,))
            .await;
    }
    if !on {
        bus.release_name(BUS_NAME).await?;
        set_front(None);
        return Ok(());
    }
    bus.object_server().at(BUS_PATH, Reports).await?;
    bus.request_name(BUS_NAME).await?;
    if source() == Source::Kwin {
        load_kwin_script(&bus).await?;
    }
    Ok(())
}

const KWIN_SCRIPT: &str = "work.zebu.desktop.focus";

async fn load_kwin_script(bus: &zbus::Connection) -> Result<(), super::BusError> {
    // KWin reads the file itself, so it goes where only this person can write
    let dir = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").ok_or("no XDG_RUNTIME_DIR")?);
    let file = dir.join("zebu-focus-kwin.js");
    std::fs::write(&file, include_str!("zebu-focus-kwin.js"))?;
    let reply = bus
        .call_method(
            Some("org.kde.KWin"),
            "/Scripting",
            Some("org.kde.kwin.Scripting"),
            "loadScript",
            &(file.to_string_lossy().as_ref(), KWIN_SCRIPT),
        )
        .await?;
    let id: i32 = reply.body().deserialize()?;
    // Plasma 6 has the script at /Scripting/Script3, Plasma 5 at /3
    for path in [format!("/Scripting/Script{id}"), format!("/{id}")] {
        if bus.call_method(Some("org.kde.KWin"), path.as_str(), Some("org.kde.kwin.Script"), "run", &()).await.is_ok() {
            return Ok(());
        }
    }
    Err("KWin did not run the focus script".into())
}

// ---- GNOME's extension --------------------------------------------------------

const EXTENSION: &str = "focus@zebu.work";
/// Extensions became ES modules in GNOME 45; this one is written as one.
const OLDEST_GNOME: u32 = 45;
/// Versions the extension names besides the running one. It touches three
/// long-stable things, so an upgrade of GNOME should not switch it off.
const NEWEST_GNOME: u32 = 60;

fn extension_dir() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))?;
    Some(data.join("gnome-shell/extensions").join(EXTENSION))
}

fn gnome_version() -> Option<u32> {
    let version: String = super::wait(async {
        let reply = super::session_bus()
            .await?
            .call_method(
                Some("org.gnome.Shell"),
                "/org/gnome/Shell",
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &("org.gnome.Shell", "ShellVersion"),
            )
            .await?;
        let value: zbus::OwnedVariant = reply.body().deserialize()?;
        Ok(String::try_from(value)?)
    })?;
    version.split('.').next()?.parse().ok()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ExtensionState {
    /// The running Shell has never heard of it.
    Unknown,
    Active,
    Inactive,
}

fn extension_state() -> ExtensionState {
    let info: Option<HashMap<String, zbus::OwnedVariant>> = super::wait(async {
        let reply = super::session_bus()
            .await?
            .call_method(
                Some("org.gnome.Shell.Extensions"),
                "/org/gnome/Shell/Extensions",
                Some("org.gnome.Shell.Extensions"),
                "GetExtensionInfo",
                &(EXTENSION,),
            )
            .await?;
        Ok(reply.body().deserialize()?)
    });
    match info.unwrap_or_default().remove("state").and_then(|s| f64::try_from(s).ok()) {
        None => ExtensionState::Unknown,
        Some(state) if state == 1.0 => ExtensionState::Active,
        Some(_) => ExtensionState::Inactive,
    }
}

fn extension_access(state: ExtensionState, installed: bool) -> &'static str {
    match state {
        ExtensionState::Active => "ok",
        ExtensionState::Unknown if installed => "relogin",
        _ => "extension",
    }
}

fn extension_metadata() -> String {
    let versions: Vec<String> = (OLDEST_GNOME..=NEWEST_GNOME).map(|v| v.to_string()).collect();
    serde_json::json!({
        "uuid": EXTENSION,
        "name": "Zebu Focus",
        "description": "Tells the Zebu desktop app which window is in front, for its Focus tab. Only while focus tracking is on in Zebu; Zebu keeps it on this computer.",
        "url": "https://github.com/zebu-time-tracker/zebu-desktop",
        "shell-version": versions,
    })
    .to_string()
}

/// "Allow" in the Focus settings: put the extension in place and switch it on.
/// GNOME looks for new extensions when a session starts, so the first time it
/// takes a new login.
pub fn request_access() {
    if source() != Source::Gnome {
        return;
    }
    let Some(dir) = extension_dir() else { return };
    let written = std::fs::create_dir_all(&dir)
        .and_then(|_| std::fs::write(dir.join("metadata.json"), extension_metadata()))
        .and_then(|_| std::fs::write(dir.join("extension.js"), include_str!("zebu-focus.js")));
    if let Err(error) = written {
        eprintln!("focus: could not install the GNOME extension: {error}");
        return;
    }
    // a Shell that already knows it can switch it on now…
    let enabled = super::wait(async {
        let reply = super::session_bus()
            .await?
            .call_method(
                Some("org.gnome.Shell.Extensions"),
                "/org/gnome/Shell/Extensions",
                Some("org.gnome.Shell.Extensions"),
                "EnableExtension",
                &(EXTENSION,),
            )
            .await?;
        Ok(reply.body().deserialize::<bool>()?)
    });
    if enabled != Some(true) {
        // …one that does not reads this list at the next login
        enable_at_login();
    }
}

fn enable_at_login() {
    let schema = ["org.gnome.shell", "enabled-extensions"];
    let Ok(output) = super::system_command("gsettings").arg("get").args(schema).output() else { return };
    let current = String::from_utf8_lossy(&output.stdout).to_string();
    if let Some(list) = output.status.success().then(|| with_extension(&current)).flatten() {
        let _ = super::system_command("gsettings").arg("set").args(schema).arg(list).status();
    }
}

/// `gsettings get`'s list with ours added. None when it is already there, or
/// when the text is not a list: better not enabled than someone's list lost.
fn with_extension(current: &str) -> Option<String> {
    let list = current.trim().trim_start_matches("@as").trim();
    let inside = list.strip_prefix('[')?.strip_suffix(']')?.trim();
    let ours = format!("'{EXTENSION}'");
    if inside.contains(&ours) {
        return None;
    }
    Some(if inside.is_empty() { format!("[{ours}]") } else { format!("[{inside}, {ours}]") })
}

// ---- wlr_foreign_toplevel_management -------------------------------------------

static WATCHING: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Default)]
struct Toplevel {
    title: String,
    app_id: String,
    active: bool,
}

#[derive(Default)]
struct Toplevels {
    manager: Option<manager_v1::ZwlrForeignToplevelManagerV1>,
    bind: bool,
    offered: bool,
    windows: HashMap<wayland_client::backend::ObjectId, Toplevel>,
}

impl Toplevels {
    fn publish(&self) {
        let front = self.windows.values().find(|w| w.active);
        set_front(front.map(|w| Sample { app: app_name(&w.app_id), title: Some(w.title.clone()) }));
    }
}

fn has_toplevels() -> bool {
    let Ok(connection) = Connection::connect_to_env() else { return false };
    let mut queue = connection.new_event_queue();
    connection.display().get_registry(&queue.handle(), ());
    let mut state = Toplevels::default();
    queue.roundtrip(&mut state).is_ok() && state.offered
}

/// Follow the windows on a thread of its own, until tracking is turned off.
fn watch_toplevels() {
    if WATCHING.swap(true, Ordering::SeqCst) {
        return; // the thread from last time has not noticed it was turned off
    }
    std::thread::spawn(|| {
        if let Ok(connection) = Connection::connect_to_env() {
            let mut queue = connection.new_event_queue();
            connection.display().get_registry(&queue.handle(), ());
            let mut state = Toplevels { bind: true, ..Default::default() };
            while queue.blocking_dispatch(&mut state).is_ok() && WATCHING.load(Ordering::SeqCst) {}
        }
        WATCHING.store(false, Ordering::SeqCst);
        set_front(None);
    });
}

impl Dispatch<wl_registry::WlRegistry, ()> for Toplevels {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, handle: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            if interface == manager_v1::ZwlrForeignToplevelManagerV1::interface().name {
                state.offered = true;
                if state.bind {
                    state.manager = Some(registry.bind(name, version.min(3), handle, ()));
                }
            }
        }
    }
}

impl Dispatch<manager_v1::ZwlrForeignToplevelManagerV1, ()> for Toplevels {
    fn event(state: &mut Self, _: &manager_v1::ZwlrForeignToplevelManagerV1, event: manager_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let manager_v1::Event::Toplevel { toplevel } = event {
            state.windows.insert(toplevel.id(), Toplevel::default());
        }
    }
    event_created_child!(Toplevels, manager_v1::ZwlrForeignToplevelManagerV1, [
        manager_v1::EVT_TOPLEVEL_OPCODE => (handle_v1::ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<handle_v1::ZwlrForeignToplevelHandleV1, ()> for Toplevels {
    fn event(state: &mut Self, toplevel: &handle_v1::ZwlrForeignToplevelHandleV1, event: handle_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            handle_v1::Event::Closed => {
                state.windows.remove(&toplevel.id());
                toplevel.destroy();
                state.publish();
            }
            // everything about a window arrives in pieces, then "done"
            handle_v1::Event::Done => state.publish(),
            event => {
                let Some(window) = state.windows.get_mut(&toplevel.id()) else { return };
                match event {
                    handle_v1::Event::Title { title } => window.title = title,
                    handle_v1::Event::AppId { app_id } => window.app_id = app_id,
                    handle_v1::Event::State { state } => window.active = is_active(&state),
                    _ => {}
                }
            }
        }
    }
}

/// The states arrive as an array of 32-bit numbers in the machine's byte order.
fn is_active(states: &[u8]) -> bool {
    states.chunks_exact(4).any(|s| u32::from_ne_bytes([s[0], s[1], s[2], s[3]]) == handle_v1::State::Activated as u32)
}

// ---- X11 -----------------------------------------------------------------------

fn x11_front() -> Option<Sample> {
    use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt, Window};
    use x11rb::rust_connection::RustConnection;

    struct X {
        connection: RustConnection,
        root: Window,
        active: Atom,
        name: Atom,
        utf8: Atom,
    }
    static X: Mutex<Option<X>> = Mutex::new(None);

    fn connect() -> Option<X> {
        use x11rb::connection::Connection;
        let (connection, screen) = x11rb::connect(None).ok()?;
        let root = connection.setup().roots[screen].root;
        let atom = |name: &[u8]| Some(connection.intern_atom(false, name).ok()?.reply().ok()?.atom);
        let (active, name, utf8) = (atom(b"_NET_ACTIVE_WINDOW")?, atom(b"_NET_WM_NAME")?, atom(b"UTF8_STRING")?);
        Some(X { connection, root, active, name, utf8 })
    }

    let mut guard = X.lock().ok()?;
    if guard.is_none() {
        *guard = connect();
    }
    let x = guard.as_ref()?;
    let read = |window: Window, property: Atom, kind: Atom| x.connection.get_property(false, window, property, kind, 0, 1024).ok()?.reply().ok();
    let window = read(x.root, x.active, AtomEnum::WINDOW.into())?.value32()?.next().filter(|w| *w != 0)?;
    // "instance\0Class\0"
    let class = read(window, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into())?.value;
    let class = class.split(|b| *b == 0).filter(|part| !part.is_empty()).next_back()?;
    let title = read(window, x.name, x.utf8)
        .filter(|r| !r.value.is_empty())
        .or_else(|| read(window, AtomEnum::WM_NAME.into(), AtomEnum::ANY.into()))
        .map(|r| String::from_utf8_lossy(&r.value).to_string());
    Some(Sample { app: app_name(&String::from_utf8_lossy(class)), title })
}

// ---- names ---------------------------------------------------------------------

/// What a person calls the app behind a launcher id or window class: the name
/// its launcher gives ("org.kde.konsole" is "Konsole"), else the id made legible.
fn app_name(id: &str) -> String {
    static NAMES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    if id.is_empty() {
        return String::new();
    }
    let Ok(mut names) = NAMES.lock() else { return legible(id) };
    names
        .get_or_insert_with(HashMap::new)
        .entry(id.to_string())
        .or_insert_with(|| launcher_name(id).unwrap_or_else(|| legible(id)))
        .clone()
}

fn launcher_name(id: &str) -> Option<String> {
    if id.contains('/') {
        return None; // an id, not a way out of the directories below
    }
    let home = std::env::var("XDG_DATA_HOME").ok().or_else(|| std::env::var("HOME").ok().map(|h| format!("{h}/.local/share")));
    let shared = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    let dirs = home.into_iter().chain(shared.split(':').map(str::to_string)).chain(["/var/lib/flatpak/exports/share".to_string()]);
    let files = [format!("{id}.desktop"), format!("{}.desktop", id.to_lowercase())];
    dirs.flat_map(|dir| files.iter().map(move |file| PathBuf::from(&dir).join("applications").join(file)).collect::<Vec<_>>())
        .find_map(|path| name_in(&std::fs::read_to_string(path).ok()?))
}

/// `Name=` of the launcher itself, not of one of its actions.
fn name_in(launcher: &str) -> Option<String> {
    launcher
        .lines()
        .skip_while(|line| line.trim() != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .find_map(|line| line.strip_prefix("Name="))
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
}

fn legible(id: &str) -> String {
    let last = if id.matches('.').count() >= 2 { id.rsplit('.').next().unwrap_or(id) } else { id };
    let mut letters = last.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_is_added_to_the_list_that_is_there() {
        assert_eq!(with_extension("@as []\n").as_deref(), Some("['focus@zebu.work']"));
        assert_eq!(with_extension("['a@b', 'c@d']\n").as_deref(), Some("['a@b', 'c@d', 'focus@zebu.work']"));
        // already on, or not a list at all: leave it
        assert_eq!(with_extension("['focus@zebu.work']"), None);
        assert_eq!(with_extension(""), None);
        assert_eq!(with_extension("No such schema"), None);
    }

    #[test]
    fn what_the_settings_say_follows_the_shell_first() {
        assert_eq!(extension_access(ExtensionState::Active, true), "ok");
        assert_eq!(extension_access(ExtensionState::Unknown, true), "relogin");
        assert_eq!(extension_access(ExtensionState::Unknown, false), "extension");
        // known but switched off: "Allow" switches it on, no new login needed
        assert_eq!(extension_access(ExtensionState::Inactive, true), "extension");
    }

    #[test]
    fn the_extension_says_which_gnome_it_is_for() {
        let metadata: serde_json::Value = serde_json::from_str(&extension_metadata()).unwrap();
        assert_eq!(metadata["uuid"], EXTENSION);
        assert!(metadata["shell-version"].as_array().unwrap().contains(&"50".into()));
    }

    #[test]
    fn a_window_is_in_front_when_its_states_say_activated() {
        let states = |list: &[u32]| list.iter().flat_map(|s| s.to_ne_bytes()).collect::<Vec<u8>>();
        assert!(is_active(&states(&[0, 2])));
        assert!(!is_active(&states(&[0, 1])));
        assert!(!is_active(&[]));
    }

    #[test]
    fn an_app_is_called_what_its_launcher_calls_it() {
        let launcher = "[Desktop Entry]\nType=Application\nName[de]=Texteditor\nName=Text Editor\n\n[Desktop Action new]\nName=New Window\n";
        assert_eq!(name_in(launcher).as_deref(), Some("Text Editor"));
        assert_eq!(name_in("[Desktop Action new]\nName=New Window\n"), None);
        assert_eq!(legible("org.kde.konsole"), "Konsole");
        assert_eq!(legible("foot"), "Foot");
        assert_eq!(legible("Navigator.app"), "Navigator.app");
        assert_eq!(launcher_name("../../etc/passwd"), None);
    }
}
