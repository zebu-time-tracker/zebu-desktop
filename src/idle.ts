// Idle detection's decisions, none of which performs a fetch (board #333).
//
// The server owns idle now. This app used to keep "idle since" to itself, from
// the OS counter, so a night away could be under-counted and a prompt already
// answered on another device was asked again here. Now Rust only says "input
// is happening" (reported as activity, at most once a minute) and "the person
// came back" (answered by asking the server what to prompt about). What that
// answer means — ask or not, which answer is which action, and when an open
// prompt has gone stale — is all here, so it is testable without a webview.
//
// The server adds up every absence nobody has answered for (web app,
// 2026-12-15); it used to keep only the longest. This app sends its own
// threshold with the question, so pauses it would never ask about stay out
// of the total, and sends back the total it showed, so a prompt left open
// through another absence cannot remove more than it said.

/** `GET /api/timer/idle`. */
export interface IdleAnswer {
    entry_id: string | null;
    timer_started_at: string | null;
    last_activity_at?: string | null;
    idle_resolved_until?: string | null;
    /** When the absence began: a pending gap's start, else when the person was last seen. */
    idle_since: string | null;
    idle_until: string | null;
    /** The total of every absence nobody has answered for (or the open stretch when there is none). */
    idle_seconds: number;
    pending: boolean;
    /** How many absences `idle_seconds` adds up; absent on a workspace not upgraded yet. */
    absences?: number;
    /** The workspace takes the answer together with the new entry (`idle` on `POST /api/time`); absent on one not upgraded yet. */
    entry_takes_idle?: boolean;
    server_time?: string;
}

/** The running entry as this window last saw it. */
export interface RunningTimer {
    id: string;
    timer_started_at: string | null;
}

/** An absence the prompt is asking about. */
export interface IdleAsk {
    entryId: string;
    timerStartedAt: string | null;
    /** Sent back verbatim as `idle_started_at`: it is what identifies the question. */
    idleSince: string;
    minutes: number;
    /** The total the prompt shows, sent back so the server can refuse an answer to an outdated prompt. */
    seconds: number;
    /** The threshold the question was asked with; the answer must cover the same absences. */
    thresholdSeconds: number;
    /**
     * Where the last absence ended. While the server still counts the person
     * as away, that is when it was asked, since this app asks as they come
     * back; kept, so a question shown again later does not stretch to now.
     */
    until: string | null;
    /** How many absences the total adds up. */
    absences: number;
    /** Whether the new entry and this answer can be saved in one request. */
    entryTakesIdle: boolean;
}

/** What the prompt window shows beside the total: when the person was away. */
export interface IdleDetail {
    since: string;
    until: string | null;
    absences: number;
}

export const IDLE_CHOICES = ['stop', 'continue', 'new_entry', 'ignore'] as const;
export type IdleChoice = (typeof IDLE_CHOICES)[number];
/** The prompt's x: put it away without answering. The question stays open and nothing is sent. */
export const IDLE_LATER = 'later';
export type IdleAction = 'keep' | 'discard_keep' | 'discard_stop' | 'discard_new_entry';

/** `POST /api/timer/idle`. */
export interface IdleReply {
    applied: boolean;
    /** More is pending than the prompt showed: nothing changed, ask again. */
    stale?: boolean;
    idle: { started_at: string; ended_at: string; minutes: number } | null;
}

/** Activity is reported at most this often. */
export const ACTIVITY_EVERY_MS = 60_000;

/** The user's threshold as the server takes it (`threshold_seconds`). */
export const thresholdSeconds = (minutes: number): number => Math.max(1, minutes) * 60;

/** Whole minutes away, as the prompt words it — an absence is never "0 minutes". */
export const idleMinutes = (seconds: number): number => Math.max(1, Math.round(seconds / 60));

/** Two ISO stamps for the same instant, whatever offset each was written in. */
export const sameInstant = (a: string | null | undefined, b: string | null | undefined): boolean => {
    if (!a || !b) return !a && !b;
    const x = Date.parse(a);
    const y = Date.parse(b);
    return Number.isNaN(x) || Number.isNaN(y) ? a === b : x === y;
};

/** Whether the server's answer is about the timer this window has running. */
const sameTimer = (entryId: string | null, startedAt: string | null, running: RunningTimer): boolean =>
    entryId === running.id && (!startedAt || !running.timer_started_at || sameInstant(startedAt, running.timer_started_at));

/**
 * What to ask, if anything, from the server's answer. `thresholdMinutes` is
 * the user's own setting (null = idle detection off). No prompt when nothing
 * runs, when the answer is about another timer than the one on screen (it
 * changed meanwhile), or when the absence is shorter than the threshold —
 * including because it was already answered on another device.
 */
export const idleQuestion = (answer: IdleAnswer, running: RunningTimer | null, thresholdMinutes: number | null): IdleAsk | null => {
    if (thresholdMinutes === null || !running || !answer.entry_id || !answer.idle_since) return null;
    if (!sameTimer(answer.entry_id, answer.timer_started_at, running)) return null;
    if (!(answer.idle_seconds >= thresholdSeconds(thresholdMinutes))) return null;
    return {
        entryId: answer.entry_id,
        timerStartedAt: answer.timer_started_at,
        idleSince: answer.idle_since,
        minutes: idleMinutes(answer.idle_seconds),
        seconds: answer.idle_seconds,
        thresholdSeconds: thresholdSeconds(thresholdMinutes),
        until: answer.idle_until ?? answer.server_time ?? new Date().toISOString(),
        absences: Math.max(1, answer.absences ?? 1),
        entryTakesIdle: answer.entry_takes_idle === true,
    };
};

/**
 * The two ends of the time away as people read them: "12:40", or "Tue 18:20"
 * when it did not start and end today. A stretch with no end yet ends now.
 */
export const awayEnds = (since: string, until: string | null, locale: string, nowMs = Date.now()): { from: string; to: string } | null => {
    const from = new Date(since);
    const to = until ? new Date(until) : new Date(nowMs);
    if (Number.isNaN(from.getTime()) || Number.isNaN(to.getTime())) return null;
    const today = new Date(nowMs).toDateString();
    const near = nowMs - from.getTime() < 6 * 86_400_000;
    const day: Intl.DateTimeFormatOptions | null = from.toDateString() === today && to.toDateString() === today ? null : near ? { weekday: 'short' } : { day: 'numeric', month: 'short' };
    const text = (d: Date) => `${day ? `${d.toLocaleDateString(locale, day)} ` : ''}${d.toLocaleTimeString(locale, { hour: 'numeric', minute: '2-digit' })}`;
    return { from: text(from), to: text(to) };
};

/**
 * Whether an open prompt should be replaced by a fresh one about the same
 * stretch: only when the total moved by a minute or more (another absence
 * was added). A second or two of drift must not redraw it.
 */
export const askOutdated = (open: IdleAsk, fresh: IdleAsk): boolean => sameInstant(open.idleSince, fresh.idleSince) && Math.abs(fresh.seconds - open.seconds) >= 60;

/**
 * The question an answer is about. The prompt window says which total it was
 * showing when its button was pressed, and that is the question answered: a
 * newer question may already have replaced it here while its window was
 * still on the way (`shown` holds each one handed to the prompt since it
 * opened, oldest first). The server then refuses the older total as out of
 * date and the full one is asked, so nobody removes more than they read.
 * Without a total from the window (an older build of it), the current one.
 */
export const answeredAsk = (shown: readonly IdleAsk[], current: IdleAsk | null, minutes: number | null | undefined): IdleAsk | null => {
    if (!current || typeof minutes !== 'number' || current.minutes === minutes) return current;
    for (let i = shown.length - 1; i >= 0; i--) if (shown[i].minutes === minutes) return shown[i];
    return current;
};

/**
 * Whether an open prompt still stands after a fresh answer. It closes when
 * nothing runs, when the timer changed, or when `idle_since` moved — someone
 * answered it elsewhere.
 */
export const askStillOpen = (ask: IdleAsk, answer: IdleAnswer): boolean =>
    !!answer.entry_id &&
    sameTimer(answer.entry_id, answer.timer_started_at, { id: ask.entryId, timer_started_at: ask.timerStartedAt }) &&
    sameInstant(answer.idle_since, ask.idleSince);

/** Whether the prompt still matches what the timesheet shows running — no fetch needed to close it when not. */
export const askMatchesRunning = (ask: IdleAsk, running: RunningTimer | null): boolean =>
    !!running && sameTimer(ask.entryId, ask.timerStartedAt, running);

/** Each of the prompt's four buttons, as the action the server applies. */
const ACTIONS: Record<IdleChoice, IdleAction> = { stop: 'discard_stop', continue: 'discard_keep', new_entry: 'discard_new_entry', ignore: 'keep' };
/** Anything the prompt window sends that is not one of the four is "Ignore": the time stays on the clock. */
export const idleAction = (choice: string): IdleAction => (Object.prototype.hasOwnProperty.call(ACTIONS, choice) ? ACTIONS[choice as IdleChoice] : 'keep');

/** A local calendar day, YYYY-MM-DD. */
const localDate = (ms: number): string => {
    const d = new Date(ms);
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
};

/**
 * "Add X as new entry and stop timer": what the sheet opens with. Nothing is
 * sent yet. The timer stops and the time moves when that entry is saved, so
 * cancelling the sheet leaves both as they were.
 */
export const newEntryFrom = (ask: IdleAsk): { date: string; minutes: number } => ({ date: localDate(Date.parse(ask.idleSince)), minutes: ask.minutes });

/** Whether input seen now should be reported: at most once a minute. */
export const activityDue = (lastSentMs: number | null, nowMs: number): boolean => lastSentMs === null || nowMs - lastSentMs >= ACTIVITY_EVERY_MS;
