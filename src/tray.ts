// What the menubar pill should show, described for the Rust side.
//
// The pill is painted by a native thread (src-tauri: `set_tray_state`,
// `spawn_tray_ticker`) that derives the elapsed time itself every second —
// webview timers stall while the popover is hidden, so the frontend must not
// be the thing that ticks. It only says *what* is on the clock: the banked
// minutes, when the running stretch began, and the localized tooltip with a
// `{time}` placeholder the ticker fills in on each minute rollover.

export interface TrayEntry {
    minutes: number;
    /** Unix ms when the running stretch began; null when the entry is stopped. */
    started_at_ms: number | null;
    /** "project, task", for the tooltip fallback. */
    detail: string | null;
    /** Localized tooltip with a literal `{time}` where the clock goes. */
    tooltip: string | null;
    agent_waiting: boolean;
    /** Idle time is waiting for an answer: the pill turns amber until there is one. */
    asking: boolean;
}

export interface TrayCandidate {
    minutes: number;
    timer_started_at: string | null;
    project: string | null;
    task: string | null;
    agent_waiting?: boolean;
}

/** vue-i18n's `t`, narrowed to what the tooltip needs. */
export type Translate = (key: string, named: Record<string, unknown>) => string;

/** The literal placeholder the Rust ticker substitutes; never localized. */
export const TIME_PLACEHOLDER = '{time}';

/**
 * The tray description for an entry: the running timer when there is one,
 * otherwise today's most recent entry as a paused pill, or null for idle.
 *
 * `skewMs` is how far this machine's clock runs ahead of the server's. The
 * pill is ticked in Rust against the machine's own clock, so the start time
 * handed over is shifted by the drift: five minutes fast means a start that
 * looks five minutes later, and the pill counts the real elapsed time rather
 * than five minutes of work nobody did (board #49).
 *
 * `hint` is a second line for the tooltip — the hotkey that presses the pill's
 * button — so the place the mouse goes to start and stop is also where the
 * keyboard way is learned (board #569).
 *
 * `question` is the idle question's title while one waits for an answer: it
 * leads the tooltip and turns the pill amber.
 */
export function trayEntry(entry: TrayCandidate | null, t: Translate, skewMs = 0, hint = '', question = ''): TrayEntry | null {
    if (!entry) return null;
    const running = entry.timer_started_at !== null;
    const started = running ? new Date(entry.timer_started_at as string).getTime() + skewMs : NaN;
    const detail = [entry.project, entry.task].filter(Boolean).join(', ');
    const status = detail
        ? t(running ? 'tray.tooltipRunning' : 'tray.tooltipStopped', { detail, time: TIME_PLACEHOLDER })
        : t('tray.tooltipIdle', { time: TIME_PLACEHOLDER });
    const told = question && running ? `${question}\n${status}` : status;
    const tooltip = hint ? `${told}\n${hint}` : told;
    return {
        minutes: entry.minutes,
        // an unparseable start reads as a stopped entry rather than a frozen clock
        started_at_ms: running && Number.isFinite(started) ? started : null,
        detail: detail || null,
        tooltip,
        agent_waiting: running && !!entry.agent_waiting,
        asking: running && !!question,
    };
}
