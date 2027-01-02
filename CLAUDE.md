# Zebu desktop

Tauri 2 menubar timer: Vue 3 + TypeScript frontend (`src/`), Rust shell
(`src-tauri/`) that renders the tray pill, watches OS idle time from a native
thread, and talks to the web app's API (`src/api.ts`).

## Commands

```bash
npm test                  # node --test on tests/*.test.ts + i18n:check
npm run lint              # vue-tsc
(cd src-tauri && cargo test)   # Rust unit tests (idle math, tray rendering)
npm run tauri dev         # run the app
```

Releases: `scripts/release.sh` (`--minor`/`--major`/`X.Y.Z`, `--dry-run` to
rehearse) is the way to cut one — it checks the repo, runs the gate, sets the
version in `package.json`, `tauri.conf.json` and `Cargo.toml` plus both
lockfiles, then commits, tags and pushes. GitHub Actions then builds, signs
and notarises (needs `TAURI_SIGNING_PRIVATE_KEY`, `APPLE_*` secrets) and
publishes `latest.json` for the in-app updater. See `docs/release.md`.

## Conventions

- Keep the timer focused: anything that is not start/stop/switch/edit-today
  opens the web app instead of growing the popover.
- **Which entry the menubar is about is the server's answer, not ours.**
  `GET /api/timesheet` returns `active` (the running entry, else the one
  touched most recently on the latest day of work) and `active_as_of`. Read
  `active`; never re-derive it from `entries`, which is ordered by
  `created_at`. `src/active.ts` reads the answer, orders two replies so a slow
  one cannot overwrite a fresher one, and falls back to the old guess on a
  workspace that predates board #49. Everything that needs "the current
  timer" — the pill, `running`, Resume, the pill's ▶ — reads `activeEntry`,
  so the app cannot disagree with itself.
- **Idle is the server's answer, not ours** (board #333, API in the web
  app's `docs/idle-detection.md`). Rust (`spawn_idle_watcher`) only watches
  input while a timer runs: `input-seen` (at most once a minute) becomes
  `POST /api/timer/activity`, and `idle-return` (input after a pause, or
  wake) becomes `GET /api/timer/idle` *before* that input is reported, as
  does launch with a timer running. The server's minutes and the user's
  threshold decide the prompt; every answer goes to `POST /api/timer/idle`,
  and a pulse refetch re-asks so a prompt answered elsewhere closes. The
  server's total is every absence nobody has answered for: send the
  threshold with the question (`threshold_seconds`), redraw an open prompt
  whose total has grown, and send the total shown with the answer
  (`idle_seconds`; on `stale` ask again). Every
  rule is in `src/idle.ts`; keep no idle state locally. Webview timers are throttled while
  hidden, so never rely on `setInterval` for anything time-critical: the tray
  pill ticks from `spawn_tray_ticker` (the frontend only describes what is on
  the clock via `set_tray_state`, see `src/tray.ts`), and the same thread
  drives both refresh beats.
- **The app asks "did anything change?", not "give me everything".** Rust
  emits `pulse-due` — every 2 s while a clock runs, every 30 s while none
  does, chosen from the frame it is already painting — and the frontend reads
  `GET /api/timer/pulse`, a version token and a running flag. It refetches the
  timesheet only when that token moves. `refresh-due` still fires, but at five
  minutes, as the backstop for a pulse that cannot be reached or a workspace
  too old to serve it. Every rule is in `src/pulse.ts` and none of it performs
  a fetch, so it is all testable without a webview. The cadences match the web
  app's (`resources/js/lib/timer.ts` there) on purpose: one person watching
  the same timer in a tab and in the menubar should not see one notice a stop
  long before the other.
- **A running clock counts down to the whole minute, never to the nearest.**
  Forty seconds is 0:00, here and in the browser and in the terminal client:
  the server floors a running entry (`currentMinutes()`) and every client
  shows what the server would say. Both formatters in `src/duration.ts` and
  Rust's `format_clock` go through that one rule. What gets *billed* is a
  different question and is not ours: stopping rounds, with a one-minute
  minimum, on the server.
- **Timer changes are pushed; the pulse is the backstop.** `GET /api/me`
  returns a `broadcast` block (or `null`) naming the workspace's Reverb
  socket and the person's private channel. The webview reads it
  (`src/live.ts`) and hands it to Rust (`set_live_source`), and Rust keeps
  the websocket up on a tokio task (`src-tauri/src/live.rs`: Pusher
  protocol 7, channel auth via `POST /api/broadcasting/auth`, pong to ping,
  reconnect with backoff), because a webview socket would stall with the
  popover hidden. Rust emits `live-changed` for every push — the frontend
  runs it through `onPushed` in `src/pulse.ts`, the same state the pulse
  uses, so a change is never fetched twice — and `live-state` when the
  subscription comes up or drops; coming back after a drop asks for one
  refetch. While subscribed the ticker slows the pulse to 30 s whatever
  runs. No `broadcast` block means nothing changes: the pulse runs as
  before.
- The idle prompt is its own always-on-top window (`show_idle_prompt`, label
  `idle`, `src/IdlePrompt.vue`) so it is never clipped by the timer list's
  frame; it only presents the question — App.vue still owns what the answers
  do, via the `idle-choice` event. Its x and Escape send `later`, which is not
  an answer: the row and the tray pill stay amber, and the question is back
  when the popover is next opened or its total grows.
- Insights is its own window too (`toggle_insights`, label `insights`,
  `src/Insights.vue`), placed beside the popover and sized to what its content
  measures, so the stats and charts are not squeezed into the timer's frame.
  It and the popover hide together only when focus leaves the app.
- The tray pill is two controls (`on_pill_click`): a left-click on the
  play/pause artwork plays or pauses the entry the pill shows
  (`tray-toggle-timer`), one on the clock opens/closes the popover, and on the
  idle "0:00" pill the whole thing opens the popover on a new timer
  (`tray-open-new-timer`). Right-click is the plain open/close on Windows; on
  macOS it brings up the item's menu (start/stop, new timer, dashboard,
  Insights, Settings…, Quit), the same `TRAY_MENU` that is the whole
  interaction on Linux. Rust
  splits the click with `pill_zone` (the drawn pill's width from
  `PILL_WIDTH`, the button's edge at `tray_icon::BUTTON_END`) and branches on
  `TRAY_STATE`; App.vue owns what the two events do, the same split as
  `idle-choice`.
- **On macOS the pill is drawn like a native menu bar item** (board #626):
  no ground, no colour, the system font, always a template image, so the
  menu bar inks it for light and dark. Amber for the idle question is the one
  exception. Do not bring back a drawn box or the green.
- **Windows and Linux draw tray icons square**, so there (`tray_icon::SQUARE`) the
  icon is the pill's button alone — green ❚❚ running, ▶ stopped, faded ▶
  when nothing is tracked today. On Windows the clock goes in the tooltip, and a left-click
  opens/closes the popover (no clock to split the click on). The popover is placed by
  `popover_position` from the tray rect and the work area, so it opens up
  from a bottom taskbar; `click_reopens` stops the click whose press blurred
  the popover from opening it again. `tauri-plugin-single-instance` makes a
  second launch show the first copy's popover (Windows and Linux; macOS does
  that itself). macOS-only settings (Show in Dock) are hidden elsewhere, and
  hotkeys read Ctrl+Alt+Shift+Win+S off a Mac (`formatAccelerator`).
  `.github/workflows/ci.yml` runs the Rust tests on all three platforms.
- **The three platforms stay level: a feature that ships on one ships on all,
  or the app says why not.** What Linux needs is in `src-tauri/src/linux/`,
  and each part asks the desktop what it offers rather than guessing by name:
  - `mod.rs` `prepare()` runs before GTK. It picks X11 (through Xwayland) so
    the popover can be placed, and restarts an AppImage with the system's
    `libwayland-client`: the bundled one leaves the window blank with the
    system's graphics driver.
  - The tray is a menu, because a click is not reported. The clock is the label
    beside the icon. The menu's words come from the frontend (`set_labels`).
    Without a tray (plain GNOME), the popover opens at launch and does not hide
    when it loses focus.
  - Idle comes from GNOME's idle monitor, `ext_idle_notify_v1`, or the X11
    screen saver extension.
  - Focus comes from X11, `wlr_foreign_toplevel_management`, a KWin script or a
    GNOME Shell extension (`focus@zebu.work`), which the person installs
    from the Focus tab. `focus_access` says which step is left.
  - Hotkeys go through the desktop portal on Wayland. The desktop asks once,
    and rows it refuses are cleared (`shortcuts-refused`). A desktop without
    that portal shows a command for each action instead (`zebu-desktop
    toggle-timer`), to bind in its own settings.
- **Linux packages update with the system.** The `.deb` and `.rpm` add an apt
  or dnf repository (`src-tauri/packaging/`), which `scripts/linux-repo.sh`
  builds and signs at release. `update_source` tells the frontend, which then
  offers no update of its own. See `docs/release.md`.
- The window's height is `fit_popover`'s decision, from the frontend's
  measurements: the chrome, the day's rows, and a *floor* the open entry
  sheet sets so it is not made to scroll inside a window sized for the day. Rust still clamps everything to the display's work area, so a short
  screen scrolls. Anything that changes the window's height belongs in that
  one path, not in a `setSize` of its own.
- Settings are a window of their own (`open_settings`, label `settings`,
  `src/Settings.vue`, board #627): an ordinary titled window, opened by the
  gear, ⌘, or the menu bar item's menu, built when asked for and gone when
  closed. Do not move them back into the popover. It is laid out as a system
  settings window, not a web form: a bar of four panes (General, Keyboard
  shortcuts, Focus, Account) that on macOS is the title bar itself, a form
  whose labels are right-aligned against their controls, push buttons rather
  than links, and the system's accent colour on a Mac. It sizes itself to the
  pane on show. Both windows keep a copy of the preferences
  (`src/usePrefs.ts`): each stores on change and reads again on the other's
  `storage` event, and only the popover hands them to Rust. Signing out and
  the live dot stay the popover's, over the `settings-disconnect` and
  `live-state` events. The shortcut recorders are shared with the first-run
  card (`src/shortcutRows.ts`, styles in `src/settings.css`).
- On macOS the windows are drawn the way the system draws its own (board
  #628): `main.ts` stamps `data-platform="mac"` and `src/mac.css` holds every
  difference — the system font, a plain header instead of the green banner,
  the system's checkbox and pop-up button, and a see-through ground over the
  popover material `tauri.macos.conf.json` asks for. That file restates the
  whole `main` window (a platform config replaces the array), so a change to
  the window in `tauri.conf.json` goes in both. Green is for what is running
  and the primary action, not for chrome. Windows and Linux are untouched.
  The popover keeps the shared design (board #631): its control sizes, the
  sheet from the bottom, the Stop and Resume bars, the key hints on the
  buttons, and green for selection, hover and focus. Only the Settings window
  takes Mac control sizes and the system accent colour. In the popover the
  Mac-only rules are the focus ring and nothing under 11px.
- Symbols are drawn (`src/Icon.vue`), never typed: a ▶ or ✕ character is a
  different size in every font and an emoji in some. A new one is a path in
  that file.
- Presets (a saved project + task) are a list and a picker, not a management
  screen: they live in `localStorage` under `zebu.presets`, filed by
  workspace, and every rule worth testing is in `src/presets.ts`. The ☆ in the
  footer and the "show presets" hotkey open the same popout.
- Global hotkeys are registered in Rust (`set_shortcut`, `ShortcutAction`) and
  each one ends in the call a click already makes; the frontend only owns the
  bindings (`src/shortcuts.ts`). Adding an action means a name in both lists
  and a slot in `SHORTCUTS`. Three are offered once, on a card the
  first time the popover opens (board #569: `defaultShortcuts`, `offer` in
  App.vue): ⌥⌘N and ⌥⌘T as in Harvest for Mac, ⌥⌘P for start/stop, which
  Harvest has no key for. Windows and Linux are offered Ctrl+Alt+Shift+N, T
  and P (board #574), because Ctrl+Alt alone types characters on many layouts.
  The card is the whole onboarding — the Settings
  tab's own recorder rows and one "Turn on" — so keep it to that: no steps,
  no second screen. Nothing is registered before "Turn on", a default never
  replaces a row the person bound, and either answer is final
  (`prefs.shortcutDefaults`); changing the offer means bumping
  `shortcutDefaultsVersion`, for the platforms it changes on. A press that
  cannot start anything (locked week, invoiced entry, a failed request)
  shows the popover rather than doing nothing: the hotkey is pressed with
  another app in front, where silence reads as broken.
- **In a search picker, Tab is Return** (board #569; `tabOutcome` in
  `src/picker.ts`): it takes the highlighted row and moves to the next field.
  The exceptions are a list nobody typed in or walked (Tab passes through
  and changes nothing) and a query with no match (Tab stays put, so the old
  value is not kept behind a query that reads as a new one). The matcher
  (`src/fuzzy.ts`) grades each query word — whole word, word start, initials,
  inside a word, abbreviation — and refuses letters scattered across
  unrelated words; `Hits.vue` marks what matched. The presets list uses the
  same matcher and the same keys.
- Focus tracking (board #401) is opt-in and local: Rust's `spawn_focus_watcher`
  (`src-tauri/src/focus.rs`) samples nothing until `set_focus_tracking` turns
  it on, and writes spans only to `focus.jsonl` in the app data dir, pruned
  after 14 days. Never send spans to the server. The grouping and suggestion
  rules are in `src/focus.ts`; `src/FocusPanel.vue` shows the day in the
  Insights window, from its own header button (`src/insightsView.ts`; greyed
  and leading to Settings while tracking is off), and a suggestion only opens the new-entry sheet (`focus-log`).
- Ten locales in `src/locales`; `npm run i18n:check` after touching text.

## Task board (lite-kan) — shared across the Zebu suite

The MCP server `lite-kan` (https://board.alanwoo.ca) is the task list shared
between Alan and Claude. Alan is the user; assign Claude's items to Claude.
Columns: **To Do → In Progress → Review → Done**.

- **Start of every run:** read the board. Act on cards assigned to Claude in
  To Do or In Progress and on cards in Review assigned to Claude; treat new
  comments on those cards as instructions. Move a card to In Progress when
  starting on it.
- **Anything only Alan can do** (secrets, env keys, DNS, accounts, signing
  keys, manual server edits, purchases) becomes a To Do card assigned to
  Alan, with the exact commands or steps in the description. In chat, point
  to the card instead of repeating the steps.
- **Review flow:** whoever finishes a card moves it to Review and assigns it
  to the other person with a comment saying what to check and how. The
  reviewer verifies (test, probe, server check, trying the feature), then
  either moves it to Done with a comment on what was checked, or comments
  with what is wrong and assigns it back to In Progress. Nothing goes
  straight to Done.
- **After each batch of work,** update the cards: comment progress, move
  finished work to Review, add follow-ups as new cards.
- **If the server fails to connect,** say so once, keep working, and list the
  pending Alan-tasks at the end of the final message so nothing is lost.
- **`/board`** (user-level skill, `~/.claude/skills/board`, shared with Alan's
  other projects) does one such pass on demand; `/loop 10m /board` keeps it
  running in a session.
