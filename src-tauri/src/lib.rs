mod focus;
mod live;
mod tray_icon;

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{
    tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent},
    Emitter, LogicalPosition, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder,
    WindowEvent,
};
#[cfg(target_os = "linux")]
use tauri::menu::{Menu, MenuItem};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_positioner::{Position, WindowExt};

/// Whether the app currently shows in the dock / app switcher.
static DOCK_MODE: AtomicBool = AtomicBool::new(false);
/// "Hide when changing focus" preference (default on).
static HIDE_ON_BLUR: AtomicBool = AtomicBool::new(true);
/// The drawn pill's width in points, as of the last paint. The tray rect a
/// click reports is the whole status item, which macOS pads around the image;
/// knowing the pill's own width is what lets the click be placed on it.
static PILL_WIDTH: AtomicU32 = AtomicU32::new(0);

/// Linux only: our per-pixel pill icon can't render as a normal (square)
/// tray icon there, and the tray tooltip API is a documented no-op on that
/// platform — the running project/elapsed time goes in this disabled menu
/// line instead. See the tray setup in `run()` for why Linux gets a menu at
/// all: Tauri's own docs say the click event is "Unsupported" on Linux (never
/// emitted even though the icon shows), so a menu is the only way the icon
/// can be interacted with there.
#[cfg(target_os = "linux")]
static TRAY_STATUS_ITEM: std::sync::OnceLock<MenuItem<tauri::Wry>> = std::sync::OnceLock::new();

/// Seconds since the last keyboard/mouse input, for Harvest-style idle
/// detection. 0 when the platform can't tell (detection simply stays off).
#[tauri::command]
fn idle_seconds() -> u64 {
    user_idle::UserIdle::get_time()
        .map(|t| t.as_seconds())
        .unwrap_or(0)
}

/// Put the popover where it hangs from the menubar icon (without showing it).
/// The positioner only knows the tray's place once a tray event has been
/// seen; straight after launch (or when the idle watcher fires before any
/// click) it errors, so fall back to asking the tray for its rect directly.
/// Never lets the window land in the middle of the screen.
///
/// A Mac is placed in points instead (`anchor_under_menubar_icon`), because
/// the positioner's arithmetic only holds while every display has the same
/// scale; it remains the fallback there for an icon no display accounts for.
fn anchor_popover(app: &tauri::AppHandle, window: &tauri::WebviewWindow) {
    if cfg!(target_os = "macos") && anchor_under_menubar_icon(app, window) {
        return;
    }
    if window.move_window(Position::TrayCenter).is_err() {
        if let (Some(icon), Ok(win)) = (tray_anchor(app), window.outer_size()) {
            let x = icon.x + icon.width / 2.0 - win.width as f64 / 2.0;
            #[cfg(target_os = "macos")]
            let y = icon.y;
            #[cfg(not(target_os = "macos"))]
            let y = icon.y + icon.height;
            let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
        }
    }
}

// ---- the menubar icon on a Mac with more than one display -------------------
//
// GitHub issue 59: with an external monitor the popover came up in the middle
// of a screen instead of under the icon, and stayed wrong however often it was
// reopened.
//
// On a Mac, "physical pixels" are not one coordinate space. Every number is
// AppKit's points multiplied by a scale, and each party picks its own: the
// tray reports the icon times the scale of the display its menubar is on,
// while a window's position is divided by the scale of the display *that
// window* was last on. With a Retina laptop beside an ordinary monitor those
// are 2 and 1, so an icon at 1200 points went out as 2400 and came back as
// 2400 points — half a monitor away — whenever the hidden popover sat on the
// other display, which is where macOS puts it when displays come and go
// around sleep. The same mix-up handed the pill's click the wrong scale, so
// the play/pause button's edge was drawn in the wrong place for the click.
//
// So the icon is taken back to points first, by finding the display it is on,
// and the popover is positioned in points, which no scale can bend.

/// A display as AppKit lays it out: its frame in points, measured from the
/// top-left corner of the main display, and how many pixels make one point.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Display {
    frame: ScreenRect,
    scale: f64,
}

/// A menubar is 24 points tall, about 37 beside a notch, 22 on older systems.
const MENUBAR_MIN: f64 = 22.0;
const MENUBAR_MAX: f64 = 40.0;

/// How far a height is from being a menubar's.
fn menubar_misfit(height: f64) -> f64 {
    (MENUBAR_MIN - height).max(height - MENUBAR_MAX).max(0.0)
}

/// The menubar icon in points, and the display it is on, from the rect the
/// tray reports (points times the scale of the icon's own display).
///
/// The scale is not reported, so each display's is tried: the right one puts
/// the icon across the top edge of that same display. Two displays of
/// different scale can both pass — 2400 "pixels" is 1200 points on a Retina
/// laptop and also a real place on the monitor to its right — and then the
/// icon's height settles it, since only one reading is as tall as a menubar.
/// None when no display accounts for the rect (it was unplugged since).
fn tray_in_points(rect: ScreenRect, displays: &[Display]) -> Option<(ScreenRect, Display)> {
    displays
        .iter()
        .filter(|display| display.scale > 0.0)
        .filter_map(|display| {
            let s = display.scale;
            let icon = ScreenRect { x: rect.x / s, y: rect.y / s, width: rect.width / s, height: rect.height / s };
            let centre = icon.x + icon.width / 2.0;
            let across = centre >= display.frame.x && centre <= display.frame.x + display.frame.width;
            // one icon's height of slack: a menubar that hides itself parks
            // its items just above the display
            let at_the_top = (icon.y - display.frame.y).abs() <= icon.height + 1.0;
            (across && at_the_top).then_some((icon, *display))
        })
        .min_by(|a, b| menubar_misfit(a.0.height).total_cmp(&menubar_misfit(b.0.height)))
}

/// Where a popover `width` points wide hangs from the icon: centred under it,
/// its top at the icon's (macOS keeps it clear of the menubar), and moved
/// sideways as far as it takes to stay on the icon's display.
fn popover_under(icon: ScreenRect, display: ScreenRect, width: f64) -> (f64, f64) {
    let x = icon.x + icon.width / 2.0 - width / 2.0;
    (
        x.clamp(display.x, (display.x + display.width - width).max(display.x)),
        icon.y.max(display.y),
    )
}

/// The displays as they are now. Only true to its name on a Mac, where a
/// monitor's origin and size are its points times its own scale.
fn mac_displays(app: &tauri::AppHandle) -> Vec<Display> {
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|monitor| {
            let scale = monitor.scale_factor();
            let (at, size) = (monitor.position(), monitor.size());
            Display {
                frame: ScreenRect {
                    x: at.x as f64 / scale,
                    y: at.y as f64 / scale,
                    width: size.width as f64 / scale,
                    height: size.height as f64 / scale,
                },
                scale,
            }
        })
        .collect()
}

/// The icon's rect as of the last click on it, and the displays there were at
/// the time. Each display has a menubar of its own, so the click says which
/// copy of the icon the popover belongs under; the tray itself only ever
/// answers for one of them.
static TRAY_CLICKED: Mutex<Option<(ScreenRect, Vec<Display>)>> = Mutex::new(None);

fn remember_tray_click(app: &tauri::AppHandle, rect: tauri::Rect) {
    if !cfg!(target_os = "macos") {
        return;
    }
    if let Ok(mut clicked) = TRAY_CLICKED.lock() {
        *clicked = Some((tray_rect(rect), mac_displays(app)));
    }
}

/// The clicked rect, for as long as the displays are the ones it was clicked
/// on. A display plugged in, unplugged or rearranged since — waking from sleep
/// at a different desk — makes it a place that may no longer exist.
fn clicked_rect(clicked: &Option<(ScreenRect, Vec<Display>)>, displays: &[Display]) -> Option<ScreenRect> {
    clicked.as_ref().filter(|(_, then)| then.as_slice() == displays).map(|(rect, _)| *rect)
}

/// Hang the popover from the menubar icon, in points. False when the icon
/// cannot be placed on any display, which leaves it to the caller's fallback.
fn anchor_under_menubar_icon(app: &tauri::AppHandle, window: &tauri::WebviewWindow) -> bool {
    let displays = mac_displays(app);
    let clicked = TRAY_CLICKED.lock().ok().and_then(|clicked| clicked_rect(&clicked, &displays));
    let placed = clicked
        .and_then(|rect| tray_in_points(rect, &displays))
        .or_else(|| tray_anchor(app).and_then(|rect| tray_in_points(rect, &displays)));
    let Some((icon, display)) = placed else {
        return false;
    };
    let (x, y) = popover_under(icon, display.frame, MAIN_WIDTH);
    window.set_position(LogicalPosition::new(x, y)).is_ok()
}

/// The scale of the display whose menubar was clicked. None off a Mac, and
/// when the rect fits no display.
fn mac_tray_scale(app: &tauri::AppHandle, icon: ScreenRect) -> Option<f64> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    tray_in_points(icon, &mac_displays(app)).map(|(_, display)| display.scale)
}

// ---- screen units -----------------------------------------------------------
//
// The idle prompt and Insights are windows of their own, placed against the
// popover. For the reason above that sum cannot be done in pixels on a Mac —
// the popover's position is in its display's pixels and the other window's
// would be read in its own — so everything that says where a window goes is
// in *screen units*: points on a Mac, physical pixels everywhere else, where
// pixels are one space and nothing changes.

/// Whether screen units are points here.
const IN_POINTS: bool = cfg!(target_os = "macos");

/// How long one point is in screen units, on a display of `scale`.
fn point_in(scale: f64, in_points: bool) -> f64 {
    if in_points {
        1.0
    } else {
        scale
    }
}

fn point(scale: f64) -> f64 {
    point_in(scale, IN_POINTS)
}

/// A rectangle measured in the pixels of a display of `scale`, in screen units.
fn on_screen_in(pixels: ScreenRect, scale: f64, in_points: bool) -> ScreenRect {
    if !in_points || scale <= 0.0 {
        return pixels;
    }
    ScreenRect { x: pixels.x / scale, y: pixels.y / scale, width: pixels.width / scale, height: pixels.height / scale }
}

/// Where a window is and how big, in screen units.
fn window_frame(window: &tauri::WebviewWindow) -> Option<ScreenRect> {
    let scale = window.scale_factor().ok()?;
    let at = window.outer_position().ok()?;
    let size = window.outer_size().ok()?;
    let pixels = ScreenRect { x: at.x as f64, y: at.y as f64, width: size.width as f64, height: size.height as f64 };
    Some(on_screen_in(pixels, scale, IN_POINTS))
}

/// Put a window at a place given in screen units.
fn move_to(window: &tauri::WebviewWindow, x: f64, y: f64) {
    let _ = if IN_POINTS {
        window.set_position(LogicalPosition::new(x, y))
    } else {
        window.set_position(PhysicalPosition::new(x, y))
    };
}

/// Show or hide the popover, and tell the webview which it was.
///
/// The window is hidden, never closed, so the frontend is never torn down and
/// has no way of knowing it went away — but it needs to know: an unfinished
/// entry sheet left on screen is still there when the icon is next clicked
/// (board card #141). Only the time between the two events separates "clicked
/// another app for a second" from a real absence, so both are reported, and
/// only when the visibility actually changes.
fn set_popover_visible(app: &tauri::AppHandle, window: &tauri::WebviewWindow, visible: bool) {
    let was = window.is_visible().unwrap_or(false);
    let _ = if visible { window.show() } else { window.hide() };
    if was != visible {
        let _ = app.emit_to("main", "popover-visible", visible);
    }
}

/// Show the popover hanging from the menubar icon.
fn show_popover(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    anchor_popover(app, &window);
    set_popover_visible(app, &window, true);
    let _ = window.set_focus();
}

/// Put the popover away. Every path that hides it goes through here, so the
/// window always says it went away.
fn hide_popover_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        set_popover_visible(app, &window, false);
    }
}

/// The popover putting itself away: the idle prompt's answer has landed and
/// the list was only opened for that question.
#[tauri::command]
fn hide_popover(app: tauri::AppHandle) {
    hide_popover_window(&app);
}

/// The popover showing itself: the server said an absence is worth asking
/// about, and the prompt hangs from the running row in the list.
#[tauri::command]
fn open_popover(app: tauri::AppHandle) {
    show_popover(&app);
}

// ---- popover height ---------------------------------------------------------
//
// The timesheet window sizes itself to the day. The entries list gets room for
// its rows — never less than 3.5 rows (a short or empty day still has a
// comfortable list), never more than 5.5, after which it scrolls. The half row
// peeking out at the bottom is deliberate: it is what says "there is more".
// The frontend measures what it actually rendered (the chrome around the
// list, the average row height) and this side clamps and applies, so the
// numbers stay honest whatever a locale or font does to a row.

/// Logical width of the popover, matching tauri.conf.json.
const MAIN_WIDTH: f64 = 475.0;
/// The list is never shorter than this many rows…
const MIN_ROWS: f64 = 3.5;
/// …and never taller than this many; beyond that it scrolls.
const MAX_ROWS: f64 = 5.5;

/// Height of the entries list for `entries` rows of `row` px plus `extra` px
/// of non-row content (the list's padding, a locked-week note), clamped to
/// the row band.
fn list_height(entries: usize, row: f64, extra: f64) -> f64 {
    let content = entries as f64 * row + extra;
    content.clamp(MIN_ROWS * row, MAX_ROWS * row)
}

/// The whole popover: the chrome (header, week strip, banners, footer) plus
/// the list — or, when a popout is open over it, whatever height that popout
/// needs to be read without scrolling, whichever is taller. Never taller than
/// the display's work area: a short screen gets a shorter list (and a popout
/// that does scroll) rather than a window hanging off the bottom.
///
/// The floor is what board card #145 asked for. The settings popout is taller
/// than a day's timesheet, and sizing the window to the day left it scrolling
/// inside a window that had room to spare on the screen.
///
/// It is a measurement the frontend takes of the popout as rendered, not a
/// number kept here, so splitting that popout into two tabs lowered it without
/// anything on this side changing: it asks for the tab on show (~409–429 px
/// across the ten locales) instead of the whole stack (~550–569 px). It still
/// earns its keep — an empty day is shorter than either tab — it just no
/// longer holds the window open on a day that has entries in it.
fn popover_height(chrome: f64, list: f64, floor: f64, work_height: f64) -> f64 {
    let floor = if floor.is_finite() { floor.max(0.0) } else { 0.0 };
    (chrome + list).max(floor).min(work_height.max(chrome))
}

/// The frontend's measurements of the timesheet, in CSS pixels: everything
/// around the list, one entry row, how many rows the day has, what else sits
/// inside the list, and the height an open popout needs (0 when none is open).
/// Resizes the window to fit; it stays hanging from the tray icon because
/// growth keeps the top edge where it is.
#[tauri::command]
fn fit_popover(app: tauri::AppHandle, chrome: f64, row: f64, entries: usize, extra: f64, floor: f64) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if row.is_nan() || row <= 0.0 {
        return; // nothing measured yet
    }
    let scale = window.scale_factor().unwrap_or(1.0);
    let point = point(scale);
    let origin = window_frame(&window).map(|frame| (frame.x, frame.y)).unwrap_or((0.0, 0.0));
    let work = work_area(&app, origin.0 + MAIN_WIDTH * point / 2.0, origin.1 + 1.0);
    let height = popover_height(chrome, list_height(entries, row, extra), floor, work.height / point).round();
    let current = window.inner_size().map(|s| (s.height as f64 / scale).round()).unwrap_or(0.0);
    if current == height {
        return;
    }
    let _ = window.set_size(LogicalSize::new(MAIN_WIDTH, height));
    if window.is_visible().unwrap_or(false) {
        anchor_popover(&app, &window);
    }
}

/// Open the popover, or put it away when it is already up. This is what a
/// click on the menubar icon used to do; it is the secondary click's job now
/// (see the tray event handler in `run()`).
fn toggle_popover(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        set_popover_visible(app, &window, false);
        hide_insights(app); // the panel belongs to the popover
    } else {
        show_popover(app);
    }
}

// ---- idle trail -------------------------------------------------------------
//
// Board #513: an idle prompt that never appeared left nothing to say where it
// stopped. Every step from "input resumed" to "prompt on screen" now writes a
// line to idle.log in the app's log directory (Console.app shows it under
// ~/Library/Logs). Times and numbers only: no titles, no entries.

static IDLE_LOG: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
/// The log is cut back to its newest half past this size.
const IDLE_LOG_MAX: u64 = 256 * 1024;

fn idle_trail_line(line: &str) {
    let Some(path) = IDLE_LOG.get() else { return };
    if fs::metadata(path).map(|m| m.len() > IDLE_LOG_MAX).unwrap_or(false) {
        let _ = fs::rename(path, path.with_extension("log.1"));
    }
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{ms} {line}");
    }
}

/// The frontend's steps, into the same trail.
#[tauri::command]
fn idle_trail(line: String) {
    idle_trail_line(&format!("js {line}"));
}

/// Whether a timer is running, so input is worth watching. The frontend keeps
/// this current; whether an absence is worth a prompt is the server's answer
/// and the user's threshold, not ours (board #333).
static IDLE_WATCH: AtomicBool = AtomicBool::new(false);

#[tauri::command]
fn set_idle_watch(watch: bool) {
    if IDLE_WATCH.swap(watch, Ordering::SeqCst) != watch {
        idle_trail_line(&format!("rs watch={watch}"));
    }
}

/// A pause shorter than this is not a return worth asking the server about.
const RETURN_MIN_S: u64 = 60;
/// Input is reported as activity at most this often, and only when it is this recent.
const ACTIVITY_EVERY_S: u64 = 60;

/// How long the user was away, given two samples of the OS idle counter
/// taken `gap_s` seconds of wall-clock time apart. None while the stretch
/// continues (or nothing happened); Some(seconds) the moment input resumes.
///
/// Wall-clock gaps matter as much as the counter: the machine sleeping, or
/// the process being suspended, shows up as a gap far longer than the
/// sampling interval, and macOS's counter does not tick during sleep — so a
/// lid closed for two hours reads as a two-hour absence either way.
fn away_seconds(prev_idle_s: u64, gap_s: u64, idle_s: u64) -> Option<u64> {
    let still_idle = idle_s + 3 >= prev_idle_s + gap_s; // counter kept climbing (±jitter)
    if still_idle {
        return None;
    }
    let away = (prev_idle_s + gap_s).saturating_sub(idle_s);
    (away > 0).then_some(away)
}

/// Whether input `idle_s` seconds ago should be reported now, `since_last_s`
/// after the last report (None: never reported). At most once a minute, and
/// only for input within that minute.
fn activity_due(idle_s: u64, since_last_s: Option<u64>) -> bool {
    idle_s < ACTIVITY_EVERY_S && since_last_s.is_none_or(|s| s >= ACTIVITY_EVERY_S)
}

/// Watches the OS idle counter from a native thread (webview timers are
/// throttled or paused while the popover is hidden) while a timer runs, and
/// tells the frontend two things: `idle-return` when input resumes after a
/// pause (or the machine wakes), which it answers by asking the server what to
/// prompt about before it reports the input; and `input-seen` with when input
/// last happened, at most once a minute, which it reports as activity.
fn spawn_idle_watcher(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let mut prev_idle = idle_seconds();
        let mut prev_at = SystemTime::now();
        let mut reported_at: Option<SystemTime> = None;
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let now = SystemTime::now();
            let gap = now.duration_since(prev_at).unwrap_or_default().as_secs();
            let idle = idle_seconds();

            if IDLE_WATCH.load(Ordering::SeqCst) {
                let since_last = reported_at.map(|at| now.duration_since(at).unwrap_or_default().as_secs());
                let away = away_seconds(prev_idle, gap, idle);
                if gap > 10 || away.is_some_and(|a| a >= 30) {
                    idle_trail_line(&format!("rs sample prev_idle={prev_idle} gap={gap} idle={idle} away={away:?}"));
                }
                if away.is_some_and(|away| away >= RETURN_MIN_S) {
                    // the frontend reports this input itself, after asking
                    reported_at = Some(now);
                    let emitted = app.emit("idle-return", ()).is_ok();
                    idle_trail_line(&format!("rs idle-return emitted={emitted}"));
                } else if activity_due(idle, since_last) {
                    reported_at = Some(now);
                    let at_ms = now
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0)
                        .saturating_sub(idle * 1000);
                    let _ = app.emit("input-seen", serde_json::json!({ "at_ms": at_ms }));
                }
            }
            prev_idle = idle;
            prev_at = now;
        }
    });
}

// ---- idle prompt window ----------------------------------------------------
//
// The prompt used to be a callout inside the timer list's DOM, which the main
// window's frame clipped: with the running entry near the bottom of a long
// list it hung below the visible area and had to be scrolled to. It is its own
// borderless always-on-top window now, placed against the running entry's stop
// button but clamped to the monitor's work area, so it is never cut off
// wherever that entry sits.

const IDLE_LABEL: &str = "idle";
/// Logical size of the prompt: the width is fixed, the height is what the
/// webview measures once the (translated) text has been laid out.
///
/// The width fits Harvest's four stacked answers ("Continue timing and remove
/// 12h 43m") on one line in English; a longer translation wraps, and the
/// measured height follows.
const IDLE_WIDTH: f64 = 330.0;
const IDLE_HEIGHT: f64 = 240.0;
/// Breathing room between the anchor and the prompt, in logical pixels.
const IDLE_GAP: f64 = 6.0;

/// A rectangle on the screen, in screen units (points on a Mac, physical
/// pixels elsewhere) unless said to be as the tray reported it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ScreenRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// What the prompt hangs from, as the frontend measured it: CSS pixels
/// relative to the main window's webview (which fills the undecorated window).
#[derive(serde::Deserialize)]
struct AnchorRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// The absence currently being asked about. `None` once it has been answered.
struct IdlePrompt {
    minutes: u64,
    anchor: Option<ScreenRect>,
}
static IDLE_PROMPT: Mutex<Option<IdlePrompt>> = Mutex::new(None);

fn idle_prompt_pending() -> bool {
    IDLE_PROMPT.lock().map(|p| p.is_some()).unwrap_or(false)
}

/// Where to put a `size` window so it hangs off `anchor` and still fits the
/// screen: centred under the anchor, flipped above it when there is no room
/// below, then clamped into the work area. All values are screen units.
fn prompt_position(anchor: ScreenRect, size: (f64, f64), work: ScreenRect, gap: f64) -> (f64, f64) {
    let (width, height) = size;
    let below = anchor.y + anchor.height + gap;
    let above = anchor.y - height - gap;
    let bottom = work.y + work.height;
    let fits_below = below + height <= bottom;
    let fits_above = above >= work.y;
    let y = if fits_below || !fits_above { below } else { above };
    let x = anchor.x + anchor.width / 2.0 - width / 2.0;
    (
        x.clamp(work.x, (work.x + work.width - width).max(work.x)),
        y.clamp(work.y, (bottom - height).max(work.y)),
    )
}

/// The visible area of the display holding a point — the whole virtual desktop
/// when no monitor can be identified, so nothing gets clamped away blindly.
/// Screen units in, screen units out: on a Mac the lookup itself is by points
/// (it was handed pixels before, and found the wrong display or none).
fn work_area(app: &tauri::AppHandle, x: f64, y: f64) -> ScreenRect {
    let monitor = app
        .monitor_from_point(x, y)
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten());
    match monitor {
        Some(m) => {
            let area = m.work_area();
            let pixels = ScreenRect {
                x: area.position.x as f64,
                y: area.position.y as f64,
                width: area.size.width as f64,
                height: area.size.height as f64,
            };
            on_screen_in(pixels, m.scale_factor(), IN_POINTS)
        }
        None => ScreenRect { x: -1e6, y: -1e6, width: 2e6, height: 2e6 },
    }
}

/// The frontend's rect turned into screen coordinates. None when the main
/// window is hidden — an anchor no one can see points nowhere.
fn anchor_on_screen(app: &tauri::AppHandle, anchor: AnchorRect) -> Option<ScreenRect> {
    let window = app.get_webview_window("main")?;
    if !window.is_visible().unwrap_or(false) {
        return None;
    }
    let point = point(window.scale_factor().ok()?);
    let frame = window_frame(&window)?;
    Some(ScreenRect {
        x: frame.x + anchor.x * point,
        y: frame.y + anchor.y * point,
        width: anchor.width * point,
        height: anchor.height * point,
    })
}

/// The menubar icon as the tray reports it. Not screen units on a Mac: see
/// `icon_on_screen` for those.
fn tray_anchor(app: &tauri::AppHandle) -> Option<ScreenRect> {
    Some(tray_rect(app.tray_by_id("main")?.rect().ok()??))
}

/// Fallback anchor: the menubar icon, the same place the popover hangs from,
/// in screen units. On a Mac an icon no display accounts for is read at the
/// main display's scale, which is what a single display always was.
fn icon_on_screen(app: &tauri::AppHandle) -> Option<ScreenRect> {
    let rect = tray_anchor(app)?;
    if !IN_POINTS {
        return Some(rect);
    }
    tray_in_points(rect, &mac_displays(app)).map(|(icon, _)| icon).or_else(|| {
        let scale = app.primary_monitor().ok().flatten()?.scale_factor();
        Some(on_screen_in(rect, scale, true))
    })
}

/// The tray's rect as plain numbers. tray-icon reports physical pixels
/// already; on a Mac that means points times the scale of the icon's display
/// (see `tray_in_points`).
fn tray_rect(rect: tauri::Rect) -> ScreenRect {
    let position = rect.position.to_physical::<f64>(1.0);
    let size = rect.size.to_physical::<f64>(1.0);
    ScreenRect { x: position.x, y: position.y, width: size.width, height: size.height }
}

/// Size the prompt to its content, put it where it fits, and show it.
fn place_idle_prompt(app: &tauri::AppHandle, height: f64) {
    let Some(window) = app.get_webview_window(IDLE_LABEL) else {
        return;
    };
    let _ = window.set_size(LogicalSize::new(IDLE_WIDTH, height));
    let point = point(window.scale_factor().unwrap_or(1.0));
    let anchor = IDLE_PROMPT
        .lock()
        .ok()
        .and_then(|p| p.as_ref().and_then(|p| p.anchor))
        .or_else(|| icon_on_screen(app));
    if let Some(anchor) = anchor {
        let area = work_area(app, anchor.x + anchor.width / 2.0, anchor.y);
        let (x, y) = prompt_position(anchor, (IDLE_WIDTH * point, height * point), area, IDLE_GAP * point);
        move_to(&window, x, y);
    }
    let _ = window.show();
    let _ = window.set_focus();
}

/// Open the prompt for an absence. Called by the frontend, which owns the
/// decision to ask at all (a timer must be running, and only one prompt at a
/// time) and measures the running entry's stop button as the anchor.
///
/// The window is created hidden: it reveals itself through `fit_idle_prompt`
/// once its text is laid out, so it never flashes at the wrong size. The
/// watchdog covers a webview that never gets that far.
#[tauri::command]
fn show_idle_prompt(app: tauri::AppHandle, minutes: u64, anchor: Option<AnchorRect>) {
    idle_trail_line(&format!("rs show_idle_prompt minutes={minutes} anchor={}", anchor.is_some()));
    let anchor = anchor.and_then(|a| anchor_on_screen(&app, a));
    if let Ok(mut prompt) = IDLE_PROMPT.lock() {
        *prompt = Some(IdlePrompt { minutes, anchor });
    }
    if app.get_webview_window(IDLE_LABEL).is_some() {
        // reused window: it is already mounted, so tell it to re-read and re-fit
        let _ = app.emit_to(IDLE_LABEL, "idle-prompt-show", ());
    } else {
        let _ = WebviewWindowBuilder::new(&app, IDLE_LABEL, WebviewUrl::App("index.html#idle".into()))
            .title("Zebu")
            .inner_size(IDLE_WIDTH, IDLE_HEIGHT)
            .resizable(false)
            .decorations(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .shadow(true)
            .visible(false)
            .focused(false)
            .build();
    }

    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        let hidden = app
            .get_webview_window(IDLE_LABEL)
            .and_then(|w| w.is_visible().ok())
            .map(|visible| !visible)
            .unwrap_or(false);
        let exists = app.get_webview_window(IDLE_LABEL).is_some();
        idle_trail_line(&format!("rs prompt watchdog exists={exists} hidden={hidden} pending={}", idle_prompt_pending()));
        if hidden && idle_prompt_pending() {
            place_idle_prompt(&app, IDLE_HEIGHT);
        }
    });
}

/// The absence the prompt window should ask about, in whole minutes.
#[tauri::command]
fn idle_prompt_data() -> Option<u64> {
    IDLE_PROMPT.lock().ok().and_then(|p| p.as_ref().map(|p| p.minutes))
}

/// The prompt reporting the height its content needs; also what reveals it.
#[tauri::command]
fn fit_idle_prompt(app: tauri::AppHandle, height: f64) {
    place_idle_prompt(&app, height.clamp(120.0, 400.0));
}

/// Put the prompt away, whatever became of its question.
fn dismiss_idle_prompt(app: &tauri::AppHandle) {
    if let Ok(mut prompt) = IDLE_PROMPT.lock() {
        *prompt = None;
    }
    if let Some(window) = app.get_webview_window(IDLE_LABEL) {
        let _ = window.hide();
    }
}

/// The button pressed, handed back to the main window, which owns what it
/// means, with the total the prompt was showing: the main window may hold a
/// newer one by then, and the answer is to the one that was read.
#[tauri::command]
fn resolve_idle_prompt(app: tauri::AppHandle, choice: String, minutes: Option<u64>) {
    dismiss_idle_prompt(&app);
    let _ = app.emit_to("main", "idle-choice", serde_json::json!({ "choice": choice, "minutes": minutes }));
}

/// The question no longer stands — answered on another device, or the timer
/// stopped or changed — so the prompt goes without an answer from here.
#[tauri::command]
fn close_idle_prompt(app: tauri::AppHandle) {
    dismiss_idle_prompt(&app);
}

// ---- insights window -------------------------------------------------------
//
// Insights (the stats grid, the uninvoiced breakdown and the two charts) used
// to be an overlay inside the 380x330 popover, where it had to scroll to show
// content that easily fits a normal panel. Like the idle prompt it is its own
// borderless window now, sized to what its content measures and placed beside
// the popover it was opened from — so it is not limited by the timer's frame.

const INSIGHTS_LABEL: &str = "insights";
/// Logical size: the width is fixed, the height is what the webview measures
/// once the (translated, data-dependent) panel has laid out.
const INSIGHTS_WIDTH: f64 = 440.0;
const INSIGHTS_HEIGHT: f64 = 540.0;
/// Never smaller than this, however little the webview reports.
const INSIGHTS_MIN_HEIGHT: f64 = 320.0;
/// Breathing room between the popover and the panel, in logical pixels.
const INSIGHTS_GAP: f64 = 8.0;

/// Whether the panel is meant to be on screen. Set before the window exists,
/// so the watchdog below knows a fast open-then-close should stay closed.
static INSIGHTS_OPEN: AtomicBool = AtomicBool::new(false);

fn insights_wanted() -> bool {
    INSIGHTS_OPEN.load(Ordering::SeqCst)
}

/// Where to put a `size` panel so it sits beside `anchor` and still fits the
/// screen: to its right, flipped to its left when there is no room, top edges
/// aligned, then clamped into the work area. All values are screen units.
///
/// Beside, not below: the popover hangs from the menubar, so a panel this tall
/// under it would run off the bottom of every laptop display.
fn beside_position(anchor: ScreenRect, size: (f64, f64), work: ScreenRect, gap: f64) -> (f64, f64) {
    let (width, height) = size;
    let right = anchor.x + anchor.width + gap;
    let left = anchor.x - width - gap;
    let fits_right = right + width <= work.x + work.width;
    let fits_left = left >= work.x;
    let x = if fits_right || !fits_left { right } else { left };
    (
        x.clamp(work.x, (work.x + work.width - width).max(work.x)),
        anchor.y.clamp(work.y, (work.y + work.height - height).max(work.y)),
    )
}

/// The main popover's own rectangle, when it is on screen: what the panel
/// hangs off. Falls back to the menubar icon, as the idle prompt does.
fn insights_anchor(app: &tauri::AppHandle) -> Option<ScreenRect> {
    let main = app.get_webview_window("main").filter(|w| w.is_visible().unwrap_or(false));
    main.and_then(|window| window_frame(&window)).or_else(|| icon_on_screen(app))
}

/// The height to open the panel at, given what its content measured and how
/// much of the display it can have. The upper bound used to be a flat 720
/// logical pixels, which quietly cut the charts off the bottom of a panel with
/// a long uninvoiced breakdown even on a display with room to spare; a panel
/// that genuinely can't fit the screen is capped here and scrolls instead
/// (see the insights window's `overflow-y` in Insights.vue).
fn insights_height(measured: f64, available: f64) -> f64 {
    measured.clamp(INSIGHTS_MIN_HEIGHT, available.max(INSIGHTS_MIN_HEIGHT))
}

/// How tall the panel may grow on the display it will open on, in logical
/// pixels. Falls back to the fixed height when there is nothing to measure
/// against yet.
fn insights_available_height(app: &tauri::AppHandle) -> f64 {
    let Some(window) = app.get_webview_window(INSIGHTS_LABEL) else {
        return INSIGHTS_HEIGHT;
    };
    let Some(anchor) = insights_anchor(app) else {
        return INSIGHTS_HEIGHT;
    };
    let point = point(window.scale_factor().unwrap_or(1.0));
    let area = work_area(app, anchor.x + anchor.width / 2.0, anchor.y);
    area.height / point - 2.0 * INSIGHTS_GAP
}

/// Size the panel to its content, put it where it fits, and show it.
fn place_insights(app: &tauri::AppHandle, height: f64) {
    let Some(window) = app.get_webview_window(INSIGHTS_LABEL) else {
        return;
    };
    // A panel already on screen only ever resizes: it must not jump back
    // beside the popover, nor steal focus, when it refreshes its figures. It
    // still has to stay on the display, though — a refresh that adds rows
    // would otherwise push its bottom edge off the screen.
    let showing = window.is_visible().unwrap_or(false);
    let _ = window.set_size(LogicalSize::new(INSIGHTS_WIDTH, height));
    let point = point(window.scale_factor().unwrap_or(1.0));
    if showing {
        if let Some(frame) = window_frame(&window) {
            let (x, y) = (frame.x, frame.y);
            let area = work_area(app, x + INSIGHTS_WIDTH * point / 2.0, y);
            let bottom = area.y + area.height;
            let clamped = y.clamp(area.y, (bottom - height * point).max(area.y));
            if clamped != y {
                move_to(&window, x, clamped);
            }
        }
        return;
    }
    if let Some(anchor) = insights_anchor(app) {
        let area = work_area(app, anchor.x + anchor.width / 2.0, anchor.y);
        let (x, y) = beside_position(anchor, (INSIGHTS_WIDTH * point, height * point), area, INSIGHTS_GAP * point);
        move_to(&window, x, y);
    }
    let _ = window.show();
    let _ = window.set_focus();
    let _ = app.emit_to("main", "insights-visible", true);
}

/// Put the panel away and tell the popover, which draws its button as pressed
/// while it is up. Also the path taken when focus leaves the app.
fn hide_insights(app: &tauri::AppHandle) {
    INSIGHTS_OPEN.store(false, Ordering::SeqCst);
    if let Some(window) = app.get_webview_window(INSIGHTS_LABEL) {
        let _ = window.hide();
    }
    let _ = app.emit_to("main", "insights-visible", false);
}

/// Open the panel, building its window the first time and re-showing it after
/// that. It is created hidden and reveals itself through `fit_insights` once
/// its content is laid out, so it never flashes at the wrong size; the
/// watchdog covers a webview that never gets that far.
fn show_insights(app: &tauri::AppHandle) {
    INSIGHTS_OPEN.store(true, Ordering::SeqCst);
    if app.get_webview_window(INSIGHTS_LABEL).is_some() {
        // reused window: it is already mounted, so tell it to reload and re-fit
        let _ = app.emit_to(INSIGHTS_LABEL, "insights-show", ());
    } else {
        let _ = WebviewWindowBuilder::new(app, INSIGHTS_LABEL, WebviewUrl::App("index.html#insights".into()))
            .title("Zebu")
            .inner_size(INSIGHTS_WIDTH, INSIGHTS_HEIGHT)
            .resizable(false)
            .decorations(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .shadow(true)
            .visible(false)
            .focused(false)
            .build();
    }

    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        let hidden = app
            .get_webview_window(INSIGHTS_LABEL)
            .and_then(|w| w.is_visible().ok())
            .map(|visible| !visible)
            .unwrap_or(false);
        if hidden && insights_wanted() {
            place_insights(&app, INSIGHTS_HEIGHT);
        }
    });
}

/// Open the panel, or put it away again. Returns whether it is now on screen.
/// The popover's header button and the "show or hide Insights" hotkey both
/// come through here.
fn toggle_insights_window(app: &tauri::AppHandle) -> bool {
    // what was asked for, not what is on screen: a second click while the
    // panel is still measuring itself has to close it, not open it twice
    if insights_wanted() {
        hide_insights(app);
        false
    } else {
        show_insights(app);
        true
    }
}

/// The insights button in the popover's header.
#[tauri::command]
fn toggle_insights(app: tauri::AppHandle) -> bool {
    toggle_insights_window(&app)
}

/// Close the panel — its own close button, Escape, or signing out.
#[tauri::command]
fn close_insights(app: tauri::AppHandle) {
    hide_insights(&app);
}

/// The panel reporting the height its content needs; also what reveals it.
#[tauri::command]
fn fit_insights(app: tauri::AppHandle, height: f64) {
    if !insights_wanted() {
        return; // closed again while it was still measuring
    }
    let available = insights_available_height(&app);
    place_insights(&app, insights_height(height, available));
}

/// Quit the app entirely — a menubar app with no dock icon otherwise has no
/// obvious way out.
#[tauri::command]
fn quit(app: tauri::AppHandle) {
    app.exit(0);
}

/// Whether the popover hides itself when focus moves to another app.
#[tauri::command]
fn set_hide_on_blur(hide: bool) {
    HIDE_ON_BLUR.store(hide, Ordering::SeqCst);
}

/// "Hide when changing focus", for the popover and the insights panel
/// together: they are two windows of one popover, so clicking from one to the
/// other must not dismiss either. Which of them ends up with focus is only
/// settled after the blur event — the window being clicked has not been
/// focused yet — so the answer is read a moment later, and only a focus that
/// left the app at all puts both away.
fn hide_popovers_when_focus_left(app: tauri::AppHandle) {
    if !HIDE_ON_BLUR.load(Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));
        if idle_prompt_pending() {
            return; // an unanswered question keeps the list up behind it
        }
        let ours_focused = ["main", INSIGHTS_LABEL]
            .iter()
            .any(|label| app.get_webview_window(label).and_then(|w| w.is_focused().ok()).unwrap_or(false));
        if ours_focused {
            return;
        }
        hide_popover_window(&app);
        hide_insights(&app);
    });
}

/// Show or hide the app in the dock and app switcher (macOS).
#[tauri::command]
fn set_dock_visible(app: tauri::AppHandle, visible: bool) {
    DOCK_MODE.store(visible, Ordering::SeqCst);
    #[cfg(target_os = "macos")]
    {
        let _ = app.set_activation_policy(if visible {
            tauri::ActivationPolicy::Regular
        } else {
            tauri::ActivationPolicy::Accessory
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

fn apply_icon(tray: &TrayIcon, rendered: Option<(tauri::image::Image<'static>, bool)>) {
    if let Some((icon, template)) = rendered {
        PILL_WIDTH.store((icon.width() as f32 / tray_icon::SCALE).round() as u32, Ordering::SeqCst);
        // set_icon builds a fresh NSImage each time, dropping the template
        // flag — it must be re-applied with every frame or the idle pill
        // renders raw black on a dark menubar
        let _ = tray.set_icon(Some(icon));
        let _ = tray.set_icon_as_template(template);
    }
}

// ---- menubar pill ----------------------------------------------------------
//
// The pill used to be repainted by the webview on a setInterval, which macOS
// throttles (or pauses outright) while the popover is hidden — so the elapsed
// time froze until the icon was clicked and the window regained focus. Now the
// frontend only describes *what* is on the clock (banked minutes, when the
// running stretch started, project · task, the localized tooltip) whenever
// that changes, and a native thread derives the elapsed time itself every
// second, repainting only when the displayed minute rolls over.

/// The entry the pill shows, as the frontend last described it. None = idle.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
struct TrayEntry {
    /// Minutes already banked on the entry, before any running stretch.
    minutes: f64,
    /// When the running stretch began (unix ms); None when the entry is stopped.
    started_at_ms: Option<u64>,
    /// "project · task", for the tooltip fallback.
    detail: Option<String>,
    /// Localized tooltip from the frontend (which owns the locale catalogs),
    /// with a literal `{time}` where the clock goes.
    tooltip: Option<String>,
    /// Agentic work: an agent is being waited on right now.
    agent_waiting: bool,
}

/// One rendered state of the pill; equal frames are not repainted.
#[derive(Clone, Debug, PartialEq)]
struct TrayFrame {
    /// The clock text, "" when nothing is on the clock today.
    title: String,
    running: bool,
    tooltip: String,
}

static TRAY_STATE: Mutex<Option<TrayEntry>> = Mutex::new(None);
static TRAY_FRAME: Mutex<Option<TrayFrame>> = Mutex::new(None);

/// How often the ticker asks the webview to re-fetch the whole timesheet. This
/// is now only the backstop: `pulse-due` below is what actually notices a timer
/// started or stopped elsewhere, and this catches whatever that misses — the
/// endpoint being unreachable, or an old workspace that does not serve it.
///
/// The beat comes from this native thread rather than a webview interval
/// because the webview's own timers stall while the popover is hidden, which
/// is most of the time for a menubar app.
const REFRESH_NUDGE_S: u64 = 5 * 60;

/// How often the ticker asks the webview to read the pulse — the cheap "has
/// the active timer changed?" question — while a timer is running, and while
/// none is.
///
/// Two numbers rather than one because this app is open from login to
/// shutdown: asking every two seconds around the clock would be a cost nobody
/// ever goes looking for, since it never spikes. Nothing can change the answer
/// while no clock is running except somebody starting one, and thirty seconds
/// is no more often than this app already polled.
///
/// They match the web app's (resources/js/lib/timer.ts there) on purpose: the
/// same person watching the same timer in a browser tab and in the menubar
/// should not see one of them notice a stop long before the other.
const PULSE_RUNNING_S: u64 = 2;
const PULSE_IDLE_S: u64 = 30;

fn unix_ms(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Clock-style "h:mm", always rounded down like the frontend's formatMinutes
/// so the pill and the list agree — and, since the server floors a running
/// timer too, so the pill agrees with the browser beside it. A forty-second
/// timer reads 0:00 here and everywhere else.
fn format_clock(minutes: f64) -> String {
    let m = minutes.max(0.0).floor() as u64;
    format!("{}:{:02}", m / 60, m % 60)
}

/// Minutes on the clock right now: banked plus the running stretch.
fn elapsed_minutes(entry: &TrayEntry, now_ms: u64) -> f64 {
    match entry.started_at_ms {
        Some(started) => entry.minutes + now_ms.saturating_sub(started) as f64 / 60_000.0,
        None => entry.minutes,
    }
}

/// What the pill should show for `entry` at `now_ms`.
fn tray_frame(entry: Option<&TrayEntry>, now_ms: u64) -> TrayFrame {
    let Some(entry) = entry else {
        return TrayFrame { title: String::new(), running: false, tooltip: "Zebu".to_string() };
    };
    let running = entry.started_at_ms.is_some();
    let clock = format_clock(elapsed_minutes(entry, now_ms));
    let detail = entry.detail.as_deref().filter(|d| !d.is_empty());
    let tooltip = match entry.tooltip.as_deref().filter(|t| !t.is_empty()) {
        Some(template) => template.replace("{time}", &clock),
        None => match detail {
            Some(d) if running => format!("{d} · {clock}"),
            Some(d) => format!("{d} · {clock} (stopped)"),
            None => format!("Zebu — {clock}"),
        },
    };
    let title = if running && entry.agent_waiting { format!("{clock} ⏳") } else { clock };
    TrayFrame { title, running, tooltip }
}

/// Paint a frame onto the tray: the rendered pill (green pause bars + elapsed
/// while running, play + "zzzz" when idle) and the hover tooltip. Linux gets
/// the tooltip as a disabled menu line instead (see TRAY_STATUS_ITEM).
fn paint_tray(app: &tauri::AppHandle, frame: &TrayFrame) {
    let Some(tray) = app.tray_by_id("main") else {
        return;
    };
    let elapsed = (!frame.title.is_empty()).then_some(frame.title.as_str());

    #[cfg(not(target_os = "linux"))]
    apply_icon(&tray, tray_icon::render(elapsed, frame.running));
    #[cfg(target_os = "linux")]
    let _ = elapsed;
    #[cfg(target_os = "macos")]
    let _ = tray.set_title(None::<String>);

    #[cfg(target_os = "linux")]
    if let Some(item) = TRAY_STATUS_ITEM.get() {
        let _ = item.set_text(&frame.tooltip);
    }
    let _ = tray.set_tooltip(Some(frame.tooltip.clone()));
}

/// Repaint the pill if what it should show has changed since the last paint.
fn refresh_tray(app: &tauri::AppHandle) {
    let frame = {
        let state = TRAY_STATE.lock().ok();
        tray_frame(state.as_ref().and_then(|s| s.as_ref()), unix_ms(SystemTime::now()))
    };
    let changed = TRAY_FRAME.lock().map(|mut last| {
        if last.as_ref() == Some(&frame) {
            false
        } else {
            *last = Some(frame.clone());
            true
        }
    });
    if changed.unwrap_or(true) {
        paint_tray(app, &frame);
    }
}

/// The frontend describing what is on the clock. Sent when the running entry,
/// today's latest entry, the agent-waiting flag or the locale changes — never
/// on a timer. `None` clears the pill back to idle (e.g. on disconnect). The
/// click handler reads the same state to decide what a press means.
#[tauri::command]
fn set_tray_state(app: tauri::AppHandle, entry: Option<TrayEntry>) {
    if let Ok(mut state) = TRAY_STATE.lock() {
        *state = entry;
    }
    refresh_tray(&app);
}

/// Whether anything is on the clock today — a running or a paused pill, as
/// opposed to "zzzz".
fn tray_has_entry() -> bool {
    TRAY_STATE.lock().map(|s| s.is_some()).unwrap_or(false)
}

/// The two halves of the pill: the play/pause artwork, and the clock beside it.
#[derive(Debug, PartialEq)]
enum PillZone {
    Button,
    Clock,
}

/// Which half of the pill a click landed on. `click_x` is the click's offset
/// from the left edge of the tray rect and `rect_width` that rect's width,
/// both in physical pixels; `pill_width` is the drawn pill's width in points
/// (see PILL_WIDTH). The status item is wider than the image and centres it,
/// so that padding is taken off before the button's edge is compared.
fn pill_zone(click_x: f64, rect_width: f64, pill_width: f64, scale: f64) -> PillZone {
    let padding = ((rect_width - pill_width * scale) / 2.0).max(0.0);
    if click_x < padding + f64::from(tray_icon::BUTTON_END) * scale {
        PillZone::Button
    } else {
        PillZone::Clock
    }
}

/// Play or pause whatever the pill shows. Rust can't act on a timer itself
/// (auth and HTTP live in the frontend's api.ts), so the main window is told
/// what was pressed and owns what it means, the same round-trip the idle
/// prompt's answers take through `idle-choice`. Nothing on the clock ("zzzz")
/// means there is nothing to resume, so this lands in the new-entry sheet
/// instead. Both the pill's play/pause artwork and the "start or stop the
/// timer" hotkey come through here.
fn toggle_timer(app: &tauri::AppHandle) {
    if !tray_has_entry() {
        open_new_timer(app);
        return;
    }
    let _ = app.emit_to("main", "tray-toggle-timer", ());
}

/// The new-entry sheet: what the idle ("zzzz") pill lands on when there is no
/// timer to resume, and what the "start a new timer" hotkey does outright.
/// Show the popover first so the sheet opens into a window that is already
/// placed; the main webview runs whether or not the window is visible, so the
/// event needs no delay to be heard.
fn open_new_timer(app: &tauri::AppHandle) {
    show_popover(app);
    let _ = app.emit_to("main", "tray-open-new-timer", ());
}

/// The presets list, from its hotkey. Same round-trip as the sheet above: Rust
/// places the window, App.vue owns what opens inside it — the ☆ button in the
/// footer takes exactly the same path.
fn show_presets(app: &tauri::AppHandle) {
    show_popover(app);
    let _ = app.emit_to("main", "open-presets", ());
}

/// A left click on the pill. Nothing on the clock ("zzzz"): the whole pill
/// is a play button and opens the popover on a new timer. Otherwise the
/// press is placed: on the play/pause artwork it plays or pauses the entry
/// the pill shows, on the clock it opens or closes the popover — so the week,
/// insights and settings stay reachable without touching the timer.
fn on_pill_click(app: &tauri::AppHandle, position: tauri::PhysicalPosition<f64>, rect: tauri::Rect) {
    if !tray_has_entry() {
        toggle_timer(app);
        return;
    }
    let icon = tray_rect(rect);
    // The click and the rect are both in the pixels of the display that was
    // clicked, so the scale has to be that display's too (issue 59: looking
    // the click up as a point found a neighbouring display of another scale,
    // and the button's edge moved off the artwork).
    let scale = mac_tray_scale(app, icon)
        .or_else(|| {
            app.monitor_from_point(position.x, position.y)
                .ok()
                .flatten()
                .or_else(|| app.primary_monitor().ok().flatten())
                .map(|m| m.scale_factor())
        })
        .unwrap_or(f64::from(tray_icon::SCALE));
    match pill_zone(position.x - icon.x, icon.width, PILL_WIDTH.load(Ordering::SeqCst) as f64, scale) {
        PillZone::Button => toggle_timer(app),
        PillZone::Clock => toggle_popover(app),
    }
}

/// How long to wait before the next pulse, given whether a clock is running
/// and whether the live socket is subscribed. Live, every change is pushed and
/// the pulse only backstops a quietly dead socket, so it slows to the idle
/// cadence whatever runs. Split out so the choice is a plain function over two
/// bools and can be tested.
fn pulse_interval_s(running: bool, live: bool) -> u64 {
    if live {
        live::PULSE_LIVE_S
    } else if running {
        PULSE_RUNNING_S
    } else {
        PULSE_IDLE_S
    }
}

/// Native clock for the pill: repaints on minute rollovers while the popover is
/// hidden, asks the webview to read the pulse (`pulse-due`) at whichever
/// cadence the running state calls for, and every REFRESH_NUDGE_S asks it to
/// re-fetch the whole timesheet (`refresh-due`) as a backstop.
///
/// The running state is read from the frame this thread already paints, so the
/// cadence follows the clock the user can see rather than a second copy of the
/// fact that could drift from it.
fn spawn_tray_ticker(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let mut last_nudge = SystemTime::now();
        let mut last_pulse = SystemTime::now();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            refresh_tray(&app);

            let now = SystemTime::now();
            let running = TRAY_FRAME.lock().map(|f| f.as_ref().is_some_and(|f| f.running)).unwrap_or(false);
            let live = live::LIVE.load(Ordering::SeqCst);

            if now.duration_since(last_pulse).unwrap_or_default().as_secs() >= pulse_interval_s(running, live) {
                last_pulse = now;
                let _ = app.emit_to("main", "pulse-due", ());
            }

            if now.duration_since(last_nudge).unwrap_or_default().as_secs() >= REFRESH_NUDGE_S {
                last_nudge = now;
                let _ = app.emit_to("main", "refresh-due", ());
            }
        }
    });
}

// ---- global shortcuts ------------------------------------------------------
//
// System-wide hotkeys for the things the menubar can already do. They are
// registered from here rather than from the webview because several of the
// actions (the popover's show/hide, the insights window, placing the popover
// before a sheet opens in it) are Rust's own and are not commands at all, and
// because a hotkey has to fire while another app has focus — the same reason
// the tray ticker and the idle watcher are native threads. The frontend only
// owns the *bindings*: it stores them with the rest of the preferences and
// hands each one over through `set_shortcut`, which is also what replays them
// at launch.
//
// Every action ends in the same call a click already makes (`toggle_timer`,
// `open_new_timer`, `toggle_popover`, `toggle_insights_window`,
// `show_presets`), so a hotkey and a click are never two implementations of
// one behaviour.

/// The bindable actions. The names are the ones `src/shortcuts.ts` stores and
/// sends, in the order that file lists them.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ShortcutAction {
    ToggleTimer,
    NewTimer,
    TogglePopover,
    ToggleInsights,
    ShowPresets,
}

impl ShortcutAction {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "toggleTimer" => Some(Self::ToggleTimer),
            "newTimer" => Some(Self::NewTimer),
            "togglePopover" => Some(Self::TogglePopover),
            "toggleInsights" => Some(Self::ToggleInsights),
            "showPresets" => Some(Self::ShowPresets),
            _ => None,
        }
    }

    /// This action's place in SHORTCUTS.
    fn slot(self) -> usize {
        self as usize
    }

    fn perform(self, app: &tauri::AppHandle) {
        match self {
            Self::ToggleTimer => toggle_timer(app),
            Self::NewTimer => open_new_timer(app),
            Self::TogglePopover => toggle_popover(app),
            Self::ToggleInsights => {
                toggle_insights_window(app);
            }
            Self::ShowPresets => show_presets(app),
        }
    }
}

/// What each action is bound to right now, so a binding can be replaced or
/// taken back. Indexed by `ShortcutAction::slot`; None = not bound.
static SHORTCUTS: Mutex<[Option<Shortcut>; 5]> = Mutex::new([None, None, None, None, None]);

/// Claim `shortcut` for `action` and remember it. Err when the shell refuses
/// it — another app already owns the combination — in which case nothing is
/// registered and nothing is remembered.
fn register_shortcut(app: &tauri::AppHandle, action: ShortcutAction, shortcut: Shortcut) -> Result<(), ()> {
    app.global_shortcut()
        .on_shortcut(shortcut, move |app, _, event| {
            // the release is reported too; a hotkey should act once, on the press
            if event.state == ShortcutState::Pressed {
                action.perform(app);
            }
        })
        .map_err(|_| ())?;
    if let Ok(mut bound) = SHORTCUTS.lock() {
        bound[action.slot()] = Some(shortcut);
    }
    Ok(())
}

/// Bind one action, or (with no accelerator) unbind it. Takes effect at once,
/// so recording, replacing and clearing all need no restart.
///
/// The error is a code the popover translates, never prose: "taken" when the
/// system refused the combination, "invalid" when the accelerator could not be
/// parsed at all (`src/shortcuts.ts` only produces ones that do parse, so that
/// means hand-edited preferences).
#[tauri::command]
fn set_shortcut(app: tauri::AppHandle, action: String, accelerator: Option<String>) -> Result<(), String> {
    let Some(action) = ShortcutAction::parse(&action) else {
        return Err("invalid".into());
    };
    let wanted = match accelerator.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
        Some(accelerator) => Some(Shortcut::from_str(accelerator).map_err(|_| "invalid".to_string())?),
        None => None,
    };

    // Let go of this row's old binding first: re-registering a combination
    // that is still held — by this row, or by the row it is being moved off —
    // would be refused as taken.
    let previous = SHORTCUTS.lock().ok().and_then(|mut bound| bound[action.slot()].take());
    if let Some(previous) = previous {
        let _ = app.global_shortcut().unregister(previous);
    }

    let Some(shortcut) = wanted else {
        return Ok(()); // cleared
    };
    if register_shortcut(&app, action, shortcut).is_ok() {
        return Ok(());
    }
    // Something else on the machine owns it. Put the row back the way it was
    // so a refused recording costs the user the binding they already had.
    if let Some(previous) = previous {
        let _ = register_shortcut(&app, action, previous);
    }
    Err("taken".into())
}

/// The webview learned (from GET /api/me) where the workspace pushes timer
/// changes, or that it does not; None on disconnect. See src/live.rs.
#[tauri::command]
fn set_live_source(app: tauri::AppHandle, source: Option<live::LiveSource>) {
    live::set_source(app, source);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // One TLS stack for the socket and the channel auth: rustls needs to be
    // told which provider is the process default before either builds a
    // client, and the updater plugin picks ring too.
    let _ = rustls::crypto::ring::default_provider().install_default();

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_positioner::init())
        // the plugin only provides the manager here; the bindings themselves
        // are registered through `set_shortcut` (see the section above)
        .plugin(tauri_plugin_global_shortcut::Builder::new().build());

    // Auto-update is a desktop concern: the updater fetches latest.json from
    // the GitHub release (endpoint + public key in tauri.conf.json) and the
    // process plugin relaunches into the freshly installed build.
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init());

    builder
        .invoke_handler(tauri::generate_handler![
            set_tray_state,
            set_live_source,
            quit,
            idle_seconds,
            set_idle_watch,
            idle_trail,
            open_popover,
            set_dock_visible,
            set_hide_on_blur,
            fit_popover,
            hide_popover,
            show_idle_prompt,
            idle_prompt_data,
            fit_idle_prompt,
            resolve_idle_prompt,
            close_idle_prompt,
            toggle_insights,
            close_insights,
            fit_insights,
            set_shortcut,
            focus::set_focus_tracking,
            focus::focus_spans,
            focus::focus_titles_allowed,
            focus::focus_request_titles,
            focus::focus_clear,
            focus::focus_supported,
            focus::open_focus_suggestion,
            focus::open_focus_settings
        ])
        .on_window_event(|window, event| {
            // "Hide when changing focus": the popover hides itself when focus
            // moves elsewhere, unless the preference turns that off.
            if let WindowEvent::Focused(false) = event {
                // An unanswered idle prompt is a question, not a popover: it
                // stays up (it loses focus the moment the list is clicked),
                // and the list stays visible behind it for context.
                if window.label() == IDLE_LABEL || idle_prompt_pending() {
                    return;
                }
                let label = window.label();
                if label == "main" || label == INSIGHTS_LABEL {
                    hide_popovers_when_focus_left(window.app_handle().clone());
                }
            }
        })
        .setup(|app| {
            // No dock icon on macOS — this is a menubar-only app by default;
            // the "Show in Dock" preference flips it at runtime.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            #[allow(unused_mut)] // only reassigned on Linux, see below
            let mut tray_builder = TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("Zebu")
                .on_tray_icon_event(|tray, event| {
                    tauri_plugin_positioner::on_tray_event(tray.app_handle(), &event);
                    if let TrayIconEvent::Click { rect, .. } = &event {
                        remember_tray_click(tray.app_handle(), *rect);
                    }

                    match event {
                        // The pill is two controls: the play/pause artwork on the
                        // left and the clock beside it (see on_pill_click).
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            position,
                            rect,
                            ..
                        } => on_pill_click(tray.app_handle(), position, rect),
                        // Secondary click keeps the plain open/close toggle, so
                        // the popover is reachable with either button.
                        TrayIconEvent::Click {
                            button: MouseButton::Right,
                            button_state: MouseButtonState::Up,
                            ..
                        } => toggle_popover(tray.app_handle()),
                        _ => {}
                    }
                });

            // Linux never emits the click event above at all (Tauri: "Unsupported.
            // The event is not emitted even though the icon is shown") — clicking
            // did nothing, which is the bug this fixes. A menu is the only
            // interaction the AppIndicator protocol offers there, so it also
            // carries the live status line the (also unsupported) tooltip can't.
            #[cfg(target_os = "linux")]
            {
                let status = MenuItem::with_id(app, "status", "Zebu", false, None::<&str>)?;
                let open = MenuItem::with_id(app, "open", "Open Zebu", true, None::<&str>)?;
                let quit = MenuItem::with_id(app, "quit", "Quit Zebu", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&status, &open, &quit])?;
                let _ = TRAY_STATUS_ITEM.set(status);
                tray_builder = tray_builder.menu(&menu).on_menu_event(|app, event| match event.id().as_ref() {
                    "open" => show_popover(app),
                    "quit" => app.exit(0),
                    _ => {}
                });
            }

            let tray = tray_builder.build(app)?;

            // start on the idle pill (Linux keeps the plain app icon set above —
            // our custom pill can't render as a normal square tray icon there)
            #[cfg(not(target_os = "linux"))]
            apply_icon(&tray, tray_icon::render(None, false));
            #[cfg(target_os = "linux")]
            let _ = &tray;

            if let Ok(dir) = app.path().app_log_dir() {
                let _ = fs::create_dir_all(&dir);
                let _ = IDLE_LOG.set(dir.join("idle.log"));
            }
            idle_trail_line("rs launch");
            spawn_idle_watcher(app.handle().clone());
            spawn_tray_ticker(app.handle().clone());
            // samples nothing until the user opts in (see focus.rs)
            focus::spawn_focus_watcher(app.handle().clone());

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            // With "Show in Dock" on, a click on the Dock icon (or opening the
            // app again from Finder or Spotlight) asks to see the app: show
            // the popover, as the menubar icon would (board #422). Without a
            // Dock icon this event does not come up.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                if DOCK_MODE.load(Ordering::SeqCst) {
                    show_popover(app);
                }
            }
            #[cfg(not(target_os = "macos"))]
            let _ = app;
            // the focus span in progress is only written when it ends; quitting ends it
            if let tauri::RunEvent::Exit = event {
                focus::flush();
            }
        });
}

#[cfg(test)]
mod tray_tests {
    use super::{format_clock, pill_zone, tray_frame, PillZone, TrayEntry, TrayFrame};

    const T0: u64 = 1_800_000_000_000; // some unix ms

    fn running(minutes: f64, started_ago_s: u64) -> TrayEntry {
        TrayEntry {
            minutes,
            started_at_ms: Some(T0 - started_ago_s * 1000),
            detail: Some("Acme · Design".into()),
            tooltip: Some("Acme · Design · {time}".into()),
            agent_waiting: false,
        }
    }

    #[test]
    fn the_clock_counts_down_to_the_whole_minute_like_every_other_client() {
        assert_eq!(format_clock(0.0), "0:00");
        assert_eq!(format_clock(0.4), "0:00");
        // Forty seconds is not a minute. The pill used to say it was, which
        // put it a minute ahead of the same timer in a browser.
        assert_eq!(format_clock(0.6), "0:00");
        assert_eq!(format_clock(0.99), "0:00");
        assert_eq!(format_clock(1.0), "0:01");
        assert_eq!(format_clock(95.0), "1:35");
        assert_eq!(format_clock(95.9), "1:35");
        assert_eq!(format_clock(-3.0), "0:00");
    }

    #[test]
    fn a_running_entry_counts_from_its_start_without_the_webview() {
        // 20 banked minutes, started 30 minutes ago: the pill says 0:50
        let frame = tray_frame(Some(&running(20.0, 30 * 60)), T0);
        assert_eq!(frame, TrayFrame { title: "0:50".into(), running: true, tooltip: "Acme · Design · 0:50".into() });
        // …and a minute later, 0:51 — without anyone sending a new state
        assert_eq!(tray_frame(Some(&running(20.0, 30 * 60)), T0 + 60_000).title, "0:51");
    }

    #[test]
    fn equal_minutes_give_equal_frames_so_nothing_is_repainted_mid_minute() {
        // Started exactly ten minutes ago, so the clock turns over on the
        // minute: every frame inside it is the same frame, and the one after
        // the turn is not.
        let entry = running(0.0, 600);
        assert_eq!(tray_frame(Some(&entry), T0), tray_frame(Some(&entry), T0 + 20_000));
        assert_eq!(tray_frame(Some(&entry), T0), tray_frame(Some(&entry), T0 + 59_000));
        assert_ne!(tray_frame(Some(&entry), T0), tray_frame(Some(&entry), T0 + 60_000));
    }

    #[test]
    fn a_stopped_entry_shows_its_banked_minutes_as_a_paused_pill() {
        let entry = TrayEntry { minutes: 125.0, started_at_ms: None, detail: Some("Acme".into()), tooltip: None, agent_waiting: false };
        let frame = tray_frame(Some(&entry), T0);
        assert_eq!(frame.title, "2:05");
        assert!(!frame.running);
        assert_eq!(frame.tooltip, "Acme · 2:05 (stopped)");
        // the clock never moves on a stopped entry
        assert_eq!(tray_frame(Some(&entry), T0 + 3_600_000).title, "2:05");
    }

    #[test]
    fn nothing_today_is_the_idle_pill() {
        assert_eq!(tray_frame(None, T0), TrayFrame { title: String::new(), running: false, tooltip: "Zebu".into() });
    }

    #[test]
    fn a_start_in_the_future_reads_as_zero_not_as_garbage() {
        // a client clock behind the server: never a negative or wrapped elapsed
        let entry = TrayEntry { started_at_ms: Some(T0 + 90_000), ..running(5.0, 0) };
        assert_eq!(tray_frame(Some(&entry), T0).title, "0:05");
    }

    #[test]
    fn waiting_on_an_agent_marks_the_running_clock() {
        let entry = TrayEntry { agent_waiting: true, ..running(0.0, 120) };
        assert_eq!(tray_frame(Some(&entry), T0).title, "0:02 ⏳");
        let stopped = TrayEntry { started_at_ms: None, agent_waiting: true, ..running(7.0, 0) };
        assert_eq!(tray_frame(Some(&stopped), T0).title, "0:07");
    }

    // A 52pt pill centred in a 120px-wide status item on a Retina display:
    // 8px of padding, then the button's edge 18pt = 36px into the pill — 44px.
    #[test]
    fn a_click_on_the_artwork_is_the_button_and_one_on_the_clock_is_not() {
        assert_eq!(pill_zone(20.0, 120.0, 52.0, 2.0), PillZone::Button);
        assert_eq!(pill_zone(43.0, 120.0, 52.0, 2.0), PillZone::Button);
        assert_eq!(pill_zone(44.0, 120.0, 52.0, 2.0), PillZone::Clock);
        assert_eq!(pill_zone(110.0, 120.0, 52.0, 2.0), PillZone::Clock);
    }

    #[test]
    fn the_status_items_padding_shifts_the_edge_and_a_wider_pill_has_less_of_it() {
        // 1x display, no padding: the edge sits at BUTTON_END itself
        assert_eq!(pill_zone(17.9, 52.0, 52.0, 1.0), PillZone::Button);
        assert_eq!(pill_zone(18.0, 52.0, 52.0, 1.0), PillZone::Clock);
        // "12:34" grew the pill to 60pt inside a 68pt item: 4pt of padding
        assert_eq!(pill_zone(21.9, 68.0, 60.0, 1.0), PillZone::Button);
        assert_eq!(pill_zone(22.0, 68.0, 60.0, 1.0), PillZone::Clock);
        // a rect narrower than the pill (never seen, but never negative padding)
        assert_eq!(pill_zone(10.0, 40.0, 52.0, 1.0), PillZone::Button);
    }
}

#[cfg(test)]
mod shortcut_tests {
    use super::{Shortcut, ShortcutAction, SHORTCUTS};
    use std::str::FromStr;

    #[test]
    fn the_action_names_are_the_ones_the_frontend_sends() {
        // src/shortcuts.ts stores these; a rename on either side breaks binding
        assert_eq!(ShortcutAction::parse("toggleTimer"), Some(ShortcutAction::ToggleTimer));
        assert_eq!(ShortcutAction::parse("newTimer"), Some(ShortcutAction::NewTimer));
        assert_eq!(ShortcutAction::parse("togglePopover"), Some(ShortcutAction::TogglePopover));
        assert_eq!(ShortcutAction::parse("toggleInsights"), Some(ShortcutAction::ToggleInsights));
        assert_eq!(ShortcutAction::parse("showPresets"), Some(ShortcutAction::ShowPresets));
        assert_eq!(ShortcutAction::parse("toggleFavourite"), None);
        assert_eq!(ShortcutAction::parse("presets"), None);
        assert_eq!(ShortcutAction::parse(""), None);
    }

    #[test]
    fn every_action_has_a_slot_of_its_own_in_the_table() {
        let slots: Vec<usize> = [
            ShortcutAction::ToggleTimer,
            ShortcutAction::NewTimer,
            ShortcutAction::TogglePopover,
            ShortcutAction::ToggleInsights,
            ShortcutAction::ShowPresets,
        ]
        .iter()
        .map(|a| a.slot())
        .collect();
        assert_eq!(slots, vec![0, 1, 2, 3, 4]);
        // a slot per action, so binding one can never overwrite another's
        assert_eq!(SHORTCUTS.lock().unwrap().len(), slots.len());
    }

    #[test]
    fn the_accelerators_the_recorder_writes_all_parse() {
        // what src/shortcuts.ts produces: modifiers in ⌃⌥⇧⌘ order, then a
        // KeyboardEvent code — the shapes global-hotkey's parser accepts
        for accelerator in ["Shift+Super+KeyS", "Control+Alt+KeyT", "Control+Alt+Shift+Super+Slash", "Super+Digit1", "Alt+F5", "Super+ArrowUp", "Control+Space", "Super+Numpad7"] {
            assert!(Shortcut::from_str(accelerator).is_ok(), "{accelerator}");
        }
        // …and a hand-edited preference that isn't one is refused, not panicked on
        assert!(Shortcut::from_str("Hyper+KeyS").is_err());
        assert!(Shortcut::from_str("Super+IntlBackslash").is_err());
    }
}

#[cfg(test)]
mod idle_tests {
    use super::{activity_due, away_seconds};

    #[test]
    fn activity_is_reported_once_a_minute_and_only_for_recent_input() {
        assert!(activity_due(0, None));
        assert!(activity_due(59, None));
        assert!(!activity_due(60, None)); // no input this minute: nothing to report
        assert!(!activity_due(3, Some(59)));
        assert!(activity_due(3, Some(60)));
    }

    #[test]
    fn a_climbing_counter_is_not_a_return() {
        assert_eq!(away_seconds(600, 2, 602), None);
        assert_eq!(away_seconds(600, 2, 601), None); // jitter
        assert_eq!(away_seconds(0, 2, 2), None);
    }

    #[test]
    fn input_after_a_long_stretch_reports_the_whole_absence() {
        // idle 15 minutes, sampled 2 s later with the counter reset by a keypress
        assert_eq!(away_seconds(900, 2, 1), Some(901));
    }

    #[test]
    fn a_wall_clock_gap_counts_as_absence() {
        // the laptop slept for two hours; macOS's counter did not tick meanwhile
        assert_eq!(away_seconds(300, 7200, 302), Some(7198));
        // …and the user pressed a key on waking
        assert_eq!(away_seconds(300, 7200, 0), Some(7500));
    }

    #[test]
    fn a_short_fidget_is_ignored_by_the_caller_threshold() {
        assert_eq!(away_seconds(40, 2, 0), Some(42)); // below any sane threshold
    }
}

#[cfg(test)]
mod prompt_position_tests {
    use super::{prompt_position, ScreenRect};

    /// A 1440x900 display with a 25px menubar, as physical pixels.
    const WORK: ScreenRect = ScreenRect { x: 0.0, y: 25.0, width: 1440.0, height: 875.0 };
    const SIZE: (f64, f64) = (330.0, 220.0);

    fn anchor(x: f64, y: f64) -> ScreenRect {
        ScreenRect { x, y, width: 24.0, height: 24.0 }
    }

    #[test]
    fn hangs_centred_under_the_anchor_when_there_is_room() {
        // stop button at the top of the list, plenty of screen below it
        assert_eq!(prompt_position(anchor(700.0, 200.0), SIZE, WORK, 6.0), (547.0, 230.0));
    }

    #[test]
    fn flips_above_the_anchor_rather_than_off_the_bottom() {
        // the running entry sits near the bottom of a long list: below would
        // run past the screen edge, so the prompt goes above the button
        assert_eq!(prompt_position(anchor(700.0, 800.0), SIZE, WORK, 6.0), (547.0, 574.0));
    }

    #[test]
    fn stays_on_screen_at_the_left_and_right_edges() {
        assert_eq!(prompt_position(anchor(4.0, 200.0), SIZE, WORK, 6.0).0, 0.0);
        assert_eq!(prompt_position(anchor(1420.0, 200.0), SIZE, WORK, 6.0).0, 1110.0);
    }

    #[test]
    fn a_screen_too_short_for_either_side_still_shows_the_whole_prompt() {
        let cramped = ScreenRect { x: 0.0, y: 0.0, width: 800.0, height: 300.0 };
        let (_, y) = prompt_position(anchor(400.0, 150.0), SIZE, cramped, 6.0);
        assert_eq!(y, 80.0); // clamped so the bottom edge lands on the work area's
    }

    #[test]
    fn a_second_display_is_placed_in_its_own_coordinates() {
        let right = ScreenRect { x: 1440.0, y: 0.0, width: 1920.0, height: 1080.0 };
        assert_eq!(prompt_position(anchor(1450.0, 100.0), SIZE, right, 6.0), (1440.0, 130.0));
    }
}

#[cfg(test)]
mod menubar_icon_tests {
    use super::{clicked_rect, popover_under, tray_in_points, Display, ScreenRect, MAIN_WIDTH};

    fn rect(x: f64, y: f64, width: f64, height: f64) -> ScreenRect {
        ScreenRect { x, y, width, height }
    }

    /// What the tray reports for an icon at `points` on a display of `scale`.
    fn reported(points: ScreenRect, scale: f64) -> ScreenRect {
        rect(points.x * scale, points.y * scale, points.width * scale, points.height * scale)
    }

    // A 14" MacBook Pro with a 1440p monitor to its right, tops level.
    const LAPTOP: Display = Display { frame: ScreenRect { x: 0.0, y: 0.0, width: 1512.0, height: 982.0 }, scale: 2.0 };
    const MONITOR: Display = Display { frame: ScreenRect { x: 1512.0, y: 0.0, width: 2560.0, height: 1440.0 }, scale: 1.0 };

    #[test]
    fn one_display_reads_back_as_it_was_laid_out() {
        let icon = rect(1200.0, 0.0, 60.0, 24.0);
        assert_eq!(tray_in_points(reported(icon, 2.0), &[LAPTOP]), Some((icon, LAPTOP)));
        // centred under the icon, top at the icon's
        assert_eq!(popover_under(icon, LAPTOP.frame, MAIN_WIDTH), (992.5, 0.0));
    }

    #[test]
    fn a_retina_icon_is_not_mistaken_for_a_place_on_the_monitor_beside_it() {
        // Issue 59. The laptop's icon at 1200 points goes out as 2400, which
        // is also a real spot along the top of the monitor to the right.
        let icon = rect(1200.0, 0.0, 60.0, 24.0);
        let out = reported(icon, LAPTOP.scale);
        assert_eq!(tray_in_points(out, &[LAPTOP, MONITOR]), Some((icon, LAPTOP)));
        assert_eq!(tray_in_points(out, &[MONITOR, LAPTOP]), Some((icon, LAPTOP)));
        assert_eq!(popover_under(icon, LAPTOP.frame, MAIN_WIDTH), (992.5, 0.0));

        // What 0.2.5 did with the same click while the hidden popover sat on
        // the monitor: tray pixels minus half a window measured at the
        // window's scale, read back at the window's scale.
        let window_scale = MONITOR.scale;
        let was = (out.x + out.width / 2.0 - MAIN_WIDTH * window_scale / 2.0) / window_scale;
        assert_eq!(was, 2222.5);
        assert!(was > MONITOR.frame.x + 700.0, "710 points into the other display, nowhere near the icon");
    }

    #[test]
    fn a_monitor_icon_is_not_mistaken_for_a_place_on_the_retina_laptop() {
        // The other way round: 2800 on the monitor halves to 1400, which is on
        // the laptop — as an icon 12 points tall, which no menubar is.
        let icon = rect(2800.0, 0.0, 60.0, 24.0);
        let out = reported(icon, MONITOR.scale);
        assert_eq!(tray_in_points(out, &[LAPTOP, MONITOR]), Some((icon, MONITOR)));
        assert_eq!(popover_under(icon, MONITOR.frame, MAIN_WIDTH), (2592.5, 0.0));
    }

    #[test]
    fn a_notch_or_an_older_system_is_still_a_menubar() {
        // 37 points beside a notch is 74 pixels: taller than usual, but far
        // nearer a menubar than a 74-point icon on the monitor would be
        let notched = rect(1200.0, 0.0, 60.0, 37.0);
        assert_eq!(tray_in_points(reported(notched, 2.0), &[MONITOR, LAPTOP]), Some((notched, LAPTOP)));
        let older = rect(2800.0, 0.0, 60.0, 22.0);
        assert_eq!(tray_in_points(reported(older, 1.0), &[LAPTOP, MONITOR]), Some((older, MONITOR)));
    }

    #[test]
    fn displays_above_and_beside_each_other_are_told_apart_by_place_alone() {
        // the laptop under the monitor, the monitor being the main display
        let above = Display { frame: rect(0.0, 0.0, 2560.0, 1440.0), scale: 1.0 };
        let below = Display { frame: rect(500.0, 1440.0, 1512.0, 982.0), scale: 2.0 };
        let icon = rect(1700.0, 1440.0, 60.0, 24.0);
        assert_eq!(tray_in_points(reported(icon, 2.0), &[above, below]), Some((icon, below)));
        // 0.2.5 hung the popover *above* an icon this far down; it belongs under it
        assert_eq!(popover_under(icon, below.frame, MAIN_WIDTH), (1492.5, 1440.0));
        // a display to the left of the main one has negative coordinates
        let left = Display { frame: rect(-1920.0, 0.0, 1920.0, 1080.0), scale: 1.0 };
        let icon = rect(-300.0, 0.0, 60.0, 24.0);
        assert_eq!(tray_in_points(reported(icon, 1.0), &[LAPTOP, left]), Some((icon, left)));
        assert_eq!(popover_under(icon, left.frame, MAIN_WIDTH), (-507.5, 0.0));
    }

    #[test]
    fn the_popover_stays_on_the_icons_display() {
        // an icon by the right edge: the popover moves left rather than
        // hanging off the screen or onto the next display
        let icon = rect(1440.0, 0.0, 60.0, 24.0);
        assert_eq!(popover_under(icon, LAPTOP.frame, MAIN_WIDTH), (1512.0 - MAIN_WIDTH, 0.0));
        let icon = rect(1520.0, 0.0, 60.0, 24.0);
        assert_eq!(popover_under(icon, MONITOR.frame, MAIN_WIDTH), (1512.0, 0.0));
        // a display narrower than the popover keeps its left edge
        assert_eq!(popover_under(rect(100.0, 0.0, 60.0, 24.0), rect(0.0, 0.0, 400.0, 300.0), MAIN_WIDTH).0, 0.0);
    }

    #[test]
    fn a_hidden_menubar_still_places_the_popover_at_the_top() {
        // "Automatically hide the menu bar" parks the item above the display
        let icon = rect(1200.0, -24.0, 60.0, 24.0);
        let (points, display) = tray_in_points(reported(icon, 2.0), &[LAPTOP, MONITOR]).unwrap();
        assert_eq!(display, LAPTOP);
        assert_eq!(popover_under(points, display.frame, MAIN_WIDTH), (992.5, 0.0));
    }

    #[test]
    fn an_icon_no_display_accounts_for_is_left_to_the_fallback() {
        // the monitor it was on is gone, and so is that stretch of desktop
        let icon = rect(3800.0, 0.0, 60.0, 24.0);
        assert_eq!(tray_in_points(reported(icon, 1.0), &[LAPTOP]), None);
        // halfway down a display is not a menubar
        assert_eq!(tray_in_points(rect(600.0, 800.0, 120.0, 48.0), &[LAPTOP]), None);
        assert_eq!(tray_in_points(rect(600.0, 0.0, 120.0, 48.0), &[]), None);
    }

    #[test]
    fn a_click_is_only_remembered_while_the_displays_stay_as_they_were() {
        let out = reported(rect(2800.0, 0.0, 60.0, 24.0), 1.0);
        let clicked = Some((out, vec![LAPTOP, MONITOR]));
        assert_eq!(clicked_rect(&clicked, &[LAPTOP, MONITOR]), Some(out));
        // woken without the monitor: the remembered place is not asked for
        assert_eq!(clicked_rect(&clicked, &[LAPTOP]), None);
        // …nor after the monitor was moved in the arrangement
        let moved = Display { frame: ScreenRect { x: -2560.0, ..MONITOR.frame }, ..MONITOR };
        assert_eq!(clicked_rect(&clicked, &[LAPTOP, moved]), None);
        assert_eq!(clicked_rect(&None, &[LAPTOP]), None);
    }
}

#[cfg(test)]
mod screen_unit_tests {
    use super::{on_screen_in, point_in, prompt_position, ScreenRect, IDLE_GAP, IDLE_WIDTH};

    fn rect(x: f64, y: f64, width: f64, height: f64) -> ScreenRect {
        ScreenRect { x, y, width, height }
    }

    #[test]
    fn off_the_mac_a_screen_unit_is_a_pixel_and_nothing_moves() {
        let pixels = rect(2400.0, 50.0, 950.0, 1080.0);
        assert_eq!(on_screen_in(pixels, 2.0, false), pixels);
        assert_eq!(point_in(1.5, false), 1.5);
    }

    #[test]
    fn on_a_mac_a_screen_unit_is_a_point_whatever_the_display() {
        assert_eq!(on_screen_in(rect(2400.0, 50.0, 950.0, 1080.0), 2.0, true), rect(1200.0, 25.0, 475.0, 540.0));
        assert_eq!(on_screen_in(rect(2400.0, 50.0, 475.0, 540.0), 1.0, true), rect(2400.0, 50.0, 475.0, 540.0));
        assert_eq!(point_in(2.0, true), 1.0);
        // a scale nobody reported is not divided by
        assert_eq!(on_screen_in(rect(10.0, 10.0, 10.0, 10.0), 0.0, true), rect(10.0, 10.0, 10.0, 10.0));
    }

    #[test]
    fn the_prompt_hangs_under_its_anchor_whichever_display_its_window_was_on() {
        // The popover is on a Retina laptop at 800 points; the prompt's own
        // window was last on a 1x monitor. In points neither scale appears.
        let popover = on_screen_in(rect(1600.0, 48.0, 950.0, 1080.0), 2.0, true);
        let stop_button = rect(popover.x + 420.0, popover.y + 200.0, 24.0, 24.0);
        let work = rect(0.0, 24.0, 1512.0, 958.0);
        let scale_of_the_prompts_window = 1.0;
        let point = point_in(scale_of_the_prompts_window, true);
        let (x, y) = prompt_position(stop_button, (IDLE_WIDTH * point, 240.0 * point), work, IDLE_GAP * point);
        assert_eq!((x, y), (1232.0 - IDLE_WIDTH / 2.0, 254.0));
    }
}

#[cfg(test)]
mod popover_height_tests {
    use super::{list_height, popover_height};

    /// An entry row with its project-stats line, and the list's bottom padding.
    const ROW: f64 = 67.0;
    const PAD: f64 = 8.0;
    /// Header + week strip + footer, as rendered.
    const CHROME: f64 = 136.0;

    #[test]
    fn a_short_or_empty_day_still_gets_three_and_a_half_rows() {
        for entries in 0..=3 {
            assert_eq!(list_height(entries, ROW, PAD), 3.5 * ROW, "{entries} entries");
        }
    }

    #[test]
    fn four_and_five_entries_fit_exactly_with_no_scrolling() {
        assert_eq!(list_height(4, ROW, PAD), 4.0 * ROW + PAD);
        assert_eq!(list_height(5, ROW, PAD), 5.0 * ROW + PAD);
    }

    #[test]
    fn six_or_more_stop_at_five_and_a_half_rows_and_scroll() {
        assert_eq!(list_height(6, ROW, PAD), 5.5 * ROW);
        assert_eq!(list_height(10, ROW, PAD), 5.5 * ROW);
    }

    #[test]
    fn a_locked_week_note_counts_as_list_content() {
        // five rows plus a note would run past 5.5 rows, so the cap wins
        assert_eq!(list_height(5, ROW, PAD + 30.0), 5.5 * ROW);
        // three rows plus a note just outgrow 3.5 rows: the note stays visible
        assert_eq!(list_height(3, ROW, PAD + 30.0), 3.0 * ROW + PAD + 30.0);
        assert_eq!(list_height(2, ROW, PAD + 30.0), 3.5 * ROW);
    }

    #[test]
    fn shorter_rows_make_a_shorter_window() {
        // a day whose projects carry no stats line renders shorter rows
        assert_eq!(list_height(6, 52.0, PAD), 5.5 * 52.0);
    }

    #[test]
    fn the_window_is_the_chrome_plus_the_list() {
        assert_eq!(popover_height(CHROME, 3.5 * ROW, 0.0, 875.0), 370.5);
        assert_eq!(popover_height(CHROME, 5.5 * ROW, 0.0, 875.0), 504.5);
    }

    #[test]
    fn a_short_screen_caps_the_window_at_its_work_area() {
        assert_eq!(popover_height(CHROME, 5.5 * ROW, 0.0, 400.0), 400.0);
        // …but never below the chrome, which cannot shrink
        assert_eq!(popover_height(CHROME, 5.5 * ROW, 0.0, 100.0), CHROME);
    }

    #[test]
    fn an_open_popout_taller_than_the_day_grows_the_window_to_it() {
        // board #145: one tab of the settings popout is ~416 tall (429 in
        // Japanese, the tallest of the ten); a 3.5-row day is not
        assert_eq!(popover_height(CHROME, 3.5 * ROW, 416.0, 875.0), 416.0);
        // a day taller than the popout keeps its own height — which is now the
        // common case, since the tabs ask for less than a day of four rows
        assert_eq!(popover_height(CHROME, 5.5 * ROW, 416.0, 875.0), 504.5);
        // and no popout open changes nothing
        assert_eq!(popover_height(CHROME, 3.5 * ROW, 0.0, 875.0), 370.5);
    }

    #[test]
    fn the_screen_still_wins_over_an_open_popout() {
        // a short screen gets a popout that scrolls, not a window off the bottom
        assert_eq!(popover_height(CHROME, 3.5 * ROW, 416.0, 400.0), 400.0);
        // a nonsense measurement is no floor at all rather than a huge window
        assert_eq!(popover_height(CHROME, 3.5 * ROW, f64::NAN, 875.0), 370.5);
        assert_eq!(popover_height(CHROME, 3.5 * ROW, f64::INFINITY, 875.0), 370.5);
        assert_eq!(popover_height(CHROME, 3.5 * ROW, -50.0, 875.0), 370.5);
    }
}

#[cfg(test)]
mod insights_height_tests {
    use super::{insights_height, INSIGHTS_MIN_HEIGHT};

    /// A 900px-tall display's work area, in logical pixels.
    const AVAILABLE: f64 = 875.0;

    #[test]
    fn takes_the_height_the_content_measured() {
        assert_eq!(insights_height(545.0, AVAILABLE), 545.0);
    }

    #[test]
    fn a_long_breakdown_grows_past_the_old_fixed_ceiling() {
        // twelve currency rows measured 745: the flat 720 cap used to slice
        // the second chart's caption off with no way to scroll to it
        assert_eq!(insights_height(745.0, AVAILABLE), 745.0);
        assert_eq!(insights_height(870.0, AVAILABLE), 870.0);
    }

    #[test]
    fn never_grows_past_what_the_display_can_show() {
        assert_eq!(insights_height(1200.0, AVAILABLE), AVAILABLE);
    }

    #[test]
    fn a_panel_still_measuring_itself_gets_a_usable_minimum() {
        assert_eq!(insights_height(0.0, AVAILABLE), INSIGHTS_MIN_HEIGHT);
    }

    #[test]
    fn a_display_shorter_than_the_minimum_still_shows_the_minimum() {
        // the whole panel scrolls there rather than opening as a sliver
        assert_eq!(insights_height(600.0, 200.0), INSIGHTS_MIN_HEIGHT);
    }
}

#[cfg(test)]
mod beside_position_tests {
    use super::{beside_position, ScreenRect};

    /// A 1440x900 display with a 25px menubar, as physical pixels.
    const WORK: ScreenRect = ScreenRect { x: 0.0, y: 25.0, width: 1440.0, height: 875.0 };
    /// The insights panel, at roughly the height its content measures.
    const SIZE: (f64, f64) = (440.0, 540.0);

    /// The popover, hanging from a menubar icon at `x`.
    fn popover(x: f64) -> ScreenRect {
        ScreenRect { x, y: 25.0, width: 475.0, height: 330.0 }
    }

    #[test]
    fn sits_to_the_right_of_the_popover_with_its_top_aligned() {
        assert_eq!(beside_position(popover(300.0), SIZE, WORK, 8.0), (783.0, 25.0));
    }

    #[test]
    fn flips_to_the_left_when_the_right_edge_is_out_of_room() {
        // menubar icon near the right corner: the popover is already there,
        // so the panel goes on its other side rather than off the screen
        assert_eq!(beside_position(popover(1050.0), SIZE, WORK, 8.0), (602.0, 25.0));
    }

    #[test]
    fn a_display_too_narrow_for_either_side_still_shows_the_whole_panel() {
        let narrow = ScreenRect { x: 0.0, y: 0.0, width: 800.0, height: 900.0 };
        assert_eq!(beside_position(popover(300.0), SIZE, narrow, 8.0).0, 360.0);
    }

    #[test]
    fn a_panel_taller_than_the_space_below_is_pulled_up_onto_the_screen() {
        // anchored low (the tray at the bottom of a Windows taskbar, say)
        let (_, y) = beside_position(ScreenRect { x: 400.0, y: 700.0, width: 24.0, height: 24.0 }, SIZE, WORK, 8.0);
        assert_eq!(y, 360.0); // bottom edge lands on the work area's
    }

    #[test]
    fn a_second_display_is_placed_in_its_own_coordinates() {
        let right = ScreenRect { x: 1440.0, y: 0.0, width: 1920.0, height: 1080.0 };
        assert_eq!(beside_position(popover(1450.0), SIZE, right, 8.0), (1933.0, 25.0));
    }
}

#[cfg(test)]
mod pulse_cadence_tests {
    use crate::{pulse_interval_s, REFRESH_NUDGE_S};

    #[test]
    fn the_pulse_is_asked_for_far_less_often_while_nothing_is_running() {
        // A menubar app is open from login to shutdown, so the idle cadence is
        // what it costs the server for most of the day.
        assert_eq!(pulse_interval_s(true, false), 2);
        assert_eq!(pulse_interval_s(false, false), 30);
        assert!(pulse_interval_s(false, false) > pulse_interval_s(true, false));
    }

    #[test]
    fn while_the_socket_is_up_the_pulse_is_only_a_backstop() {
        // Every change is pushed, so asking every two seconds as well would be
        // the very load the socket exists to remove.
        assert_eq!(pulse_interval_s(true, true), 30);
        assert_eq!(pulse_interval_s(false, true), 30);
        assert!(pulse_interval_s(true, true) > pulse_interval_s(true, false));
    }

    #[test]
    fn the_full_refetch_is_only_a_backstop_now() {
        // It used to be how a timer started elsewhere got noticed at all. The
        // pulse does that now, and this only catches what the pulse misses, so
        // it has to be far rarer than the pulse rather than competing with it.
        assert!(REFRESH_NUDGE_S > pulse_interval_s(false, false));
        assert!(REFRESH_NUDGE_S > pulse_interval_s(true, true));
    }
}
