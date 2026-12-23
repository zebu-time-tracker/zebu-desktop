//! Seconds since the last keyboard or mouse input.
//!
//! X11 keeps the number in its screen saver extension, which is all this app
//! used to ask. Under Wayland the X server we talk to is a guest that sees only
//! its own windows' input, and GNOME's does not even have the extension, so the
//! answer was a constant 0 and the idle prompt never came. The compositor has
//! to be asked: GNOME over D-Bus, the others through `ext_idle_notify_v1`.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::{ext_idle_notification_v1, ext_idle_notifier_v1};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    Mutter,
    Compositor,
    X11,
    None,
}

fn source() -> Source {
    static SOURCE: OnceLock<Source> = OnceLock::new();
    *SOURCE.get_or_init(|| {
        if !super::on_wayland() {
            Source::X11
        } else if mutter_idle_ms().is_some() {
            Source::Mutter
        } else if watch_compositor() {
            Source::Compositor
        } else {
            Source::None
        }
    })
}

pub fn seconds() -> u64 {
    match source() {
        Source::Mutter => mutter_idle_ms().unwrap_or(0) / 1000,
        Source::Compositor => idle_for(IDLE_SINCE.lock().map(|at| *at).unwrap_or(None), Instant::now()).as_secs(),
        Source::X11 => user_idle::UserIdle::get_time().map(|t| t.as_seconds()).unwrap_or(0),
        Source::None => 0,
    }
}

fn mutter_idle_ms() -> Option<u64> {
    super::wait(async {
        let reply = super::session_bus()
            .await?
            .call_method(
                Some("org.gnome.Mutter.IdleMonitor"),
                "/org/gnome/Mutter/IdleMonitor/Core",
                Some("org.gnome.Mutter.IdleMonitor"),
                "GetIdletime",
                &(),
            )
            .await?;
        Ok(reply.body().deserialize::<u64>()?)
    })
}

// ---- ext_idle_notify_v1 ------------------------------------------------------

/// The compositor says "idle" after this long and "resumed" at the next input,
/// so the count starts this far back.
const NOTICE: Duration = Duration::from_millis(1000);
/// When the last input was; None while there is input.
static IDLE_SINCE: Mutex<Option<Instant>> = Mutex::new(None);

fn idle_for(since: Option<Instant>, now: Instant) -> Duration {
    since.map(|at| now.saturating_duration_since(at)).unwrap_or_default()
}

fn note(since: Option<Instant>) {
    if let Ok(mut at) = IDLE_SINCE.lock() {
        *at = since;
    }
}

#[derive(Default)]
struct Watcher {
    notifier: Option<ext_idle_notifier_v1::ExtIdleNotifierV1>,
    seat: Option<wl_seat::WlSeat>,
}

/// Start listening, on a thread of its own. False when the compositor does not
/// speak the protocol.
fn watch_compositor() -> bool {
    let Ok(connection) = Connection::connect_to_env() else { return false };
    let mut queue = connection.new_event_queue();
    let handle = queue.handle();
    connection.display().get_registry(&handle, ());
    let mut watcher = Watcher::default();
    if queue.roundtrip(&mut watcher).is_err() {
        return false;
    }
    let (Some(notifier), Some(seat)) = (&watcher.notifier, &watcher.seat) else { return false };
    let timeout = NOTICE.as_millis() as u32;
    // A video keeps the screen awake, not the person at the desk: version 2 can
    // be asked about input alone, whatever is holding the screen saver off.
    use wayland_client::Proxy;
    if notifier.version() >= 2 {
        notifier.get_input_idle_notification(timeout, seat, &handle, ());
    } else {
        notifier.get_idle_notification(timeout, seat, &handle, ());
    }
    if queue.roundtrip(&mut watcher).is_err() {
        return false;
    }
    std::thread::spawn(move || {
        while queue.blocking_dispatch(&mut watcher).is_ok() {}
        note(None); // the compositor went away: no longer know, so not idle
    });
    true
}

impl Dispatch<wl_registry::WlRegistry, ()> for Watcher {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, handle: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "ext_idle_notifier_v1" => state.notifier = Some(registry.bind(name, version.min(2), handle, ())),
                "wl_seat" if state.seat.is_none() => state.seat = Some(registry.bind(name, 1, handle, ())),
                _ => {}
            }
        }
    }
}

impl Dispatch<ext_idle_notification_v1::ExtIdleNotificationV1, ()> for Watcher {
    fn event(_: &mut Self, _: &ext_idle_notification_v1::ExtIdleNotificationV1, event: ext_idle_notification_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            ext_idle_notification_v1::Event::Idled => note(Instant::now().checked_sub(NOTICE)),
            ext_idle_notification_v1::Event::Resumed => note(None),
            _ => {}
        }
    }
}

delegate_noop!(Watcher: ignore wl_seat::WlSeat);
delegate_noop!(Watcher: ignore ext_idle_notifier_v1::ExtIdleNotifierV1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_counts_from_the_last_input_and_is_zero_while_there_is_some() {
        let now = Instant::now() + Duration::from_secs(600);
        assert_eq!(idle_for(None, now).as_secs(), 0);
        assert_eq!(idle_for(Some(now - Duration::from_secs(90)), now).as_secs(), 90);
        assert_eq!(idle_for(Some(now + Duration::from_secs(1)), now).as_secs(), 0);
    }
}
