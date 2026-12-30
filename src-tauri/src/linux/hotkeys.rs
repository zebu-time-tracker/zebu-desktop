//! System-wide hotkeys under Wayland, through the desktop portal.
//!
//! X11 lets any client grab a key, which is what the global-shortcut plugin
//! does; under Wayland that grab only works while one of our own windows has
//! focus. The `GlobalShortcuts` portal (GNOME 48, Plasma 6, Hyprland) is the way
//! in: the app names its actions and the keys it would like, the desktop asks
//! the person, and the desktop owns the keys from then on.
//!
//! All of an app's shortcuts are bound in one call that a session takes only
//! once, so any change is a new session with the whole set. The desktop
//! remembers what it was told by id, and asks only about ids it has not seen:
//! the keys are part of the id, so changing a row asks again and starting the
//! app does not.

use super::BusError;
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use futures_util::StreamExt;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::Emitter;

/// The app as the portal knows it: the name of a launcher file.
const APP_ID: &str = "work.zebu.desktop";

/// One row of the settings that has keys: the action's name, the keys as the
/// frontend stores them, and what to call it in the desktop's own dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub action: String,
    pub keys: String,
    pub label: String,
}

static WANTED: Mutex<Vec<Binding>> = Mutex::new(Vec::new());

/// Whether hotkeys have to go through the portal here.
pub fn needed() -> bool {
    super::on_wayland()
}

/// Whether the desktop's portal can do them.
pub fn available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        super::wait(async {
            let reply = super::session_bus()
                .await?
                .call_method(
                    Some("org.freedesktop.portal.Desktop"),
                    "/org/freedesktop/portal/desktop",
                    Some("org.freedesktop.DBus.Properties"),
                    "Get",
                    &("org.freedesktop.portal.GlobalShortcuts", "version"),
                )
                .await?;
            let value: zbus::OwnedVariant = reply.body().deserialize()?;
            Ok(u32::try_from(value)?)
        })
        .is_some()
    })
}

/// Bind `action` to `keys`, or let go of it. Err when the keys have no name the
/// portal understands. Whether the person agrees comes later: rows they (or the
/// desktop) refused arrive as `shortcuts-refused`.
pub fn set(app: &tauri::AppHandle, action: &str, keys: Option<&str>, label: String) -> Result<(), ()> {
    if let Some(keys) = keys {
        trigger(keys).ok_or(())?;
    }
    {
        let mut wanted = WANTED.lock().map_err(|_| ())?;
        let before = wanted.clone();
        wanted.retain(|b| b.action != action);
        if let Some(keys) = keys {
            wanted.push(Binding { action: action.into(), keys: keys.into(), label });
        }
        if *wanted == before {
            return Ok(());
        }
    }
    changed(app);
    Ok(())
}

/// Tell the task that holds the session, starting it the first time.
fn changed(app: &tauri::AppHandle) {
    static CHANGED: OnceLock<tokio::sync::mpsc::UnboundedSender<()>> = OnceLock::new();
    let app = app.clone();
    let tell = CHANGED.get_or_init(|| {
        let (tell, told) = tokio::sync::mpsc::unbounded_channel();
        super::spawn(hold(app, told));
        tell
    });
    let _ = tell.send(());
}

async fn hold(app: tauri::AppHandle, mut changed: tokio::sync::mpsc::UnboundedReceiver<()>) {
    if changed.recv().await.is_none() {
        return;
    }
    loop {
        // launch hands over one row at a time, and so does "Turn on": one dialog for all
        while let Ok(Some(())) = tokio::time::timeout(Duration::from_millis(400), changed.recv()).await {}
        let bindings = WANTED.lock().map(|w| w.clone()).unwrap_or_default();
        if bindings.is_empty() {
            if changed.recv().await.is_none() {
                return;
            }
            continue;
        }
        if let Err(error) = serve(&app, &bindings, &mut changed).await {
            // the portal is not up yet, or went away: the keys stay as they are
            // in the settings, and it is tried again
            eprintln!("hotkeys: {error}");
            if let Ok(None) = tokio::time::timeout(Duration::from_secs(60), changed.recv()).await {
                return;
            }
        }
    }
}

/// Bind the set and act on it until it changes.
async fn serve(app: &tauri::AppHandle, bindings: &[Binding], changed: &mut tokio::sync::mpsc::UnboundedReceiver<()>) -> Result<(), BusError> {
    introduce().await;
    let portal = GlobalShortcuts::new().await?;
    let session = portal.create_session(Default::default()).await?;
    let mut pressed = portal.receive_activated().await?;
    let asked: Vec<NewShortcut> = bindings
        .iter()
        .map(|b| NewShortcut::new(id(b), b.label.clone()).preferred_trigger(trigger(&b.keys).as_deref()))
        .collect();

    let asked_at = std::time::Instant::now();
    let answer = async { portal.bind_shortcuts(&session, &asked, None, Default::default()).await?.response() };
    let bound: Vec<String> = tokio::select! {
        answer = answer => match answer {
            Ok(bound) => bound.shortcuts().iter().map(|s| s.id().to_string()).collect(),
            // the person closed the desktop's question: none of them, then
            Err(ashpd::Error::Response(why)) if declined(&why, asked_at.elapsed()) => Vec::new(),
            Err(error) => return Err(error.into()),
        },
        // changed while the desktop was still asking: start over with the new set
        _ = changed.recv() => {
            let _ = session.close().await;
            return Ok(());
        }
    };
    let missing: Vec<String> = bindings.iter().filter(|b| !bound.contains(&id(b))).map(|b| b.action.clone()).collect();
    if !missing.is_empty() {
        refused(app, missing);
    }

    loop {
        tokio::select! {
            press = pressed.next() => {
                let Some(press) = press else { return Err("the desktop portal went away".into()) };
                if let Some(action) = action_of(press.shortcut_id()).and_then(crate::ShortcutAction::parse) {
                    let handle = app.clone();
                    let _ = app.run_on_main_thread(move || action.perform(&handle));
                }
            }
            _ = changed.recv() => {
                let _ = session.close().await;
                return Ok(());
            }
        }
    }
}

/// Whether an answer without shortcuts is the person's "no". GNOME says "other"
/// when its question is cancelled, and says the same when it could not ask at
/// all; that comes back faster than anyone can read a dialog. Taking a "no" for
/// a failure would put the question up again every minute.
fn declined(why: &ashpd::desktop::ResponseError, after: Duration) -> bool {
    matches!(why, ashpd::desktop::ResponseError::Cancelled) || after >= Duration::from_millis(700)
}

fn refused(app: &tauri::AppHandle, actions: Vec<String>) {
    // the popover forgets the binding; an open Settings window says so on the row
    let _ = app.emit("shortcuts-refused", actions);
}

/// Tell the portal who is asking. It knows apps by their launcher, which an
/// AppImage has none of, so one that is not shown in any menu is put in place.
async fn introduce() {
    static DONE: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();
    DONE.get_or_init(|| async {
        if let Err(error) = write_launcher() {
            eprintln!("hotkeys: no launcher for the portal: {error}");
        }
        match ashpd::AppID::try_from(APP_ID) {
            // an older portal works the app out by itself, or does without
            Ok(app_id) => drop(ashpd::register_host_app(app_id).await),
            Err(error) => eprintln!("hotkeys: {error}"),
        }
    })
    .await;
}

fn write_launcher() -> std::io::Result<()> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .ok_or(std::io::ErrorKind::NotFound)?;
    let file = data.join("applications").join(format!("{APP_ID}.desktop"));
    let launcher = format!("[Desktop Entry]\nType=Application\nName=Zebu\nExec={}\nIcon=zebu-desktop\nNoDisplay=true\n", super::launch_command());
    if std::fs::read_to_string(&file).is_ok_and(|now| now == launcher) {
        return Ok(());
    }
    std::fs::create_dir_all(data.join("applications"))?;
    std::fs::write(file, launcher)
}

fn id(binding: &Binding) -> String {
    format!("{}:{}", binding.action, binding.keys)
}

fn action_of(id: &str) -> Option<&str> {
    id.split_once(':').map(|(action, _)| action)
}

/// The frontend's "Control+Alt+Shift+KeyP" as the portal writes it, which is
/// the freedesktop shortcuts specification: "CTRL+ALT+SHIFT+p".
fn trigger(keys: &str) -> Option<String> {
    let mut parts: Vec<&str> = keys.split('+').collect();
    let key = keysym(parts.pop()?)?;
    let mut out = Vec::new();
    for modifier in parts {
        out.push(match modifier {
            "Control" => "CTRL",
            "Alt" => "ALT",
            "Shift" => "SHIFT",
            "Super" => "LOGO",
            _ => return None,
        });
    }
    out.push(&key);
    Some(out.join("+"))
}

/// A browser's name for a key as the X keysym of the same key.
fn keysym(code: &str) -> Option<String> {
    if let Some(letter) = code.strip_prefix("Key") {
        return (letter.len() == 1).then(|| letter.to_lowercase());
    }
    if let Some(digit) = code.strip_prefix("Digit") {
        return (digit.len() == 1).then(|| digit.to_string());
    }
    if let Some(digit) = code.strip_prefix("Numpad").filter(|d| d.len() == 1) {
        return Some(format!("KP_{digit}"));
    }
    if code.strip_prefix('F').is_some_and(|n| n.parse::<u8>().is_ok()) {
        return Some(code.to_string());
    }
    let name = match code {
        "Space" => "space",
        "Enter" => "Return",
        "Tab" => "Tab",
        "Backspace" => "BackSpace",
        "Delete" => "Delete",
        "Insert" => "Insert",
        "Home" => "Home",
        "End" => "End",
        "PageUp" => "Page_Up",
        "PageDown" => "Page_Down",
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        "Backquote" => "grave",
        "Backslash" => "backslash",
        "BracketLeft" => "bracketleft",
        "BracketRight" => "bracketright",
        "Comma" => "comma",
        "Equal" => "equal",
        "Minus" => "minus",
        "Period" => "period",
        "Quote" => "apostrophe",
        "Semicolon" => "semicolon",
        "Slash" => "slash",
        "PrintScreen" => "Print",
        "Pause" => "Pause",
        "NumpadAdd" => "KP_Add",
        "NumpadDecimal" => "KP_Decimal",
        "NumpadDivide" => "KP_Divide",
        "NumpadEnter" => "KP_Enter",
        "NumpadEqual" => "KP_Equal",
        "NumpadMultiply" => "KP_Multiply",
        "NumpadSubtract" => "KP_Subtract",
        _ => return None,
    };
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_written_the_way_the_portal_reads_them() {
        assert_eq!(trigger("Control+Alt+Shift+KeyP").as_deref(), Some("CTRL+ALT+SHIFT+p"));
        assert_eq!(trigger("Super+F5").as_deref(), Some("LOGO+F5"));
        assert_eq!(trigger("Control+Digit1").as_deref(), Some("CTRL+1"));
        assert_eq!(trigger("Alt+ArrowUp").as_deref(), Some("ALT+Up"));
        assert_eq!(trigger("Control+Numpad7").as_deref(), Some("CTRL+KP_7"));
        assert_eq!(trigger("Control+Lang1"), None);
        assert_eq!(trigger("Hyper+KeyP"), None);
        assert_eq!(trigger(""), None);
    }

    #[test]
    fn a_cancelled_question_is_a_no_and_a_failed_one_is_not() {
        use ashpd::desktop::ResponseError::{Cancelled, Other};
        assert!(declined(&Cancelled, Duration::ZERO));
        assert!(declined(&Other, Duration::from_secs(3)));
        assert!(!declined(&Other, Duration::from_millis(50)));
    }

    #[test]
    fn an_id_carries_its_keys_so_that_new_keys_are_asked_about() {
        let binding = |keys: &str| Binding { action: "newTimer".into(), keys: keys.into(), label: String::new() };
        assert_ne!(id(&binding("Alt+KeyA")), id(&binding("Alt+KeyB")));
        assert_eq!(action_of(&id(&binding("Alt+KeyA"))), Some("newTimer"));
        assert_eq!(action_of("newTimer"), None);
    }
}
