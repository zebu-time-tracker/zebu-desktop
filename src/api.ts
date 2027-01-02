// Thin client for the per-workspace Zebu API, token stored in localStorage.
//
// Hosted Zebu serves every workspace from its own host ({sub}.zebu.work) and
// the API — device flow included — lives there, never on the central
// app.zebu.work site. So there is no fixed server: every request goes to the
// workspace the user connected on the connect screen.

import type { ProjectDates } from './projectDates';
import { formatDurationHuman as formatDuration, formatSpan as spanText } from './duration';
import { i18n } from './i18n';
import type { IdleAction, IdleAnswer, IdleAsk, IdleReply } from './idle';
import { readWindow, retryAfterSeconds, type Pulse } from './pulse';
import { CENTRAL_URL, DEFAULT_DOMAIN, migrateWorkspaceOrigin, resolveWorkspace, type WorkspaceResolution } from './workspace';

export { CENTRAL_URL, DEFAULT_DOMAIN };
export { elapsedMinutes, formatMinutes, parseDuration } from './duration';

const t = (key: string, named?: Record<string, unknown>) => i18n.global.t(key, named ?? {});

/**
 * Optional prefill for the workspace field in dev builds, set via
 * VITE_ZEBU_WORKSPACE (or the older VITE_ZEBU_SERVER) in .env — typically a
 * local instance such as http://127.0.0.1:8003. Ignored in release builds:
 * users always name their own workspace.
 */
export const DEV_WORKSPACE: string = import.meta.env.DEV
    ? ((import.meta.env.VITE_ZEBU_WORKSPACE as string | undefined) ?? (import.meta.env.VITE_ZEBU_SERVER as string | undefined) ?? '').replace(/\/+$/, '')
    : '';

/**
 * Normalise what the user typed into a workspace origin ('' when it isn't
 * one). Plain http is accepted for loopback hosts in every build (local
 * dev) and for any host only in dev builds; release builds insist on TLS.
 */
export function workspaceUrl(input: string): string {
    const r = resolveWorkspaceInput(input);
    return r.ok ? r.origin : '';
}

export function resolveWorkspaceInput(input: string): WorkspaceResolution {
    return resolveWorkspace(input, { allowInsecure: import.meta.env.DEV });
}

export interface Entry {
    id: string;
    date: string;
    minutes: number;
    notes: string | null;
    project: string | null;
    project_id: string;
    task: string | null;
    task_id: string | null;
    is_billable: boolean;
    locked: boolean;
    timer_started_at: string | null;
    /**
     * When the row was last touched — started, stopped, created or edited.
     * What the server decides `active` on. Optional: workspaces older than
     * board #49 do not send it.
     */
    updated_at?: string | null;
    /** Agentic work: minutes spent waiting on an AI agent, and whether one is being waited on now. */
    waiting_minutes?: number;
    waiting_subtracted?: boolean;
    agent_waiting?: boolean;
}

export interface ProjectOption extends ProjectDates {
    id: string;
    name: string;
    code: string | null;
    client: string | null;
    tasks: { id: string; name: string }[];
}

export interface ProjectStats {
    total_minutes: number;
    /** Absent, like the amount, for someone who may not see it. */
    uninvoiced_minutes?: number;
    /** What is left to invoice, in minor units of `currency`; null without a rate, absent from an older server. */
    uninvoiced_amount?: number | null;
    currency?: string;
    /** What an hour of the running timer adds to the amount; null when nothing. */
    running_rate_amount?: number | null;
    budget_pct?: number | null;
    /** Set when the minutes include running timers (no ?banked=1): nothing is added on top. */
    live_included?: boolean;
}

export interface Timesheet {
    week_start: string;
    entries: Entry[];
    running: Entry | null;
    /**
     * The entry the menubar is about, decided by the server (board #49): the
     * running one when a timer runs, else the entry touched most recently on
     * the user's latest day of work. Read it, never derive it — see
     * src/active.ts. Absent (not null) on a workspace older than #49; `null`
     * means the user has never tracked anything.
     */
    active?: Entry | null;
    /** `active`'s `updated_at` (ISO 8601): how two replies are ordered. */
    active_as_of?: string | null;
    /**
     * The server's clock at this reply (ISO 8601). A running timer is elapsed
     * time measured from a server timestamp, so a machine whose own clock is
     * off counts wrong; see src/clock.ts. Absent on a workspace older than #49.
     */
    server_time?: string | null;
    projects: ProjectOption[];
    week_locked: boolean;
    project_stats: Record<string, ProjectStats>;
}

export interface Summary {
    today: number;
    yesterday: number;
    this_week: number;
    last_week: number;
    this_month: number;
    last_month: number;
    billable_pct_month: number;
    month_by_day: number[];
    year_by_month: number[];
    /** The year before, to compare with; a server of before 2027 leaves it out. */
    last_year_by_month?: number[];
    uninvoiced_minutes: number;
    uninvoiced_amounts: Record<string, number>;
    uninvoiced_total: number;
    base_currency: string;
    /** Set when the figures include the running timer's elapsed time (no ?banked=1): nothing is added on top. */
    live_included?: boolean;
}

// One-time migrations of what older builds persisted.
try {
    // Builds before the workspace field offered a "Custom Server…" option and
    // persisted its URL under zebu.server. A token issued by some other server
    // is useless against a hosted workspace, so drop both.
    if (localStorage.getItem('zebu.server') !== null) {
        localStorage.removeItem('zebu.server');
        localStorage.removeItem('zebu.token');
    }
    // Workspaces moved from {sub}.app.zebu.work to {sub}.zebu.work; the token
    // is per workspace, so only the stored origin needs rewriting.
    const ws = localStorage.getItem('zebu.workspace');
    if (ws) {
        const migrated = migrateWorkspaceOrigin(ws);
        if (migrated !== ws) localStorage.setItem('zebu.workspace', migrated);
    }
} catch {
    /* storage unavailable — nothing to migrate */
}

const store = {
    get token(): string {
        return localStorage.getItem('zebu.token') ?? '';
    },
    set token(v: string) {
        localStorage.setItem('zebu.token', v);
    },
    /** Normalised workspace origin, e.g. https://studio.zebu.work */
    get workspace(): string {
        return localStorage.getItem('zebu.workspace') ?? '';
    },
    set workspace(v: string) {
        localStorage.setItem('zebu.workspace', v);
    },
};

/** Origin every request goes to: the connected workspace. '' until one is connected. */
export const base = (): string => store.workspace;

export const auth = store;

/**
 * Called when the workspace rejects the token (401): it was revoked in the
 * browser, or the workspace is gone. The token is already cleared by then;
 * the app uses this to fall back to the connect screen with an explanation.
 */
export const session: { onExpired: (() => void) | null } = { onExpired: null };

/** Bearer-token requests time out rather than hanging on a stalled host. */
const REQUEST_TIMEOUT_MS = 20_000;
const timeoutSignal = (): AbortSignal | undefined =>
    typeof AbortSignal !== 'undefined' && typeof AbortSignal.timeout === 'function' ? AbortSignal.timeout(REQUEST_TIMEOUT_MS) : undefined;

const jsonHeaders = { Accept: 'application/json', 'Content-Type': 'application/json' };

/**
 * The server is down for the window it announced, and said when to come back.
 *
 * `retryAfter` is its `Retry-After` header in seconds, or null when it did not
 * send one — treat that as "unknown", not as "immediately".
 */
export class Unavailable extends Error {
    constructor(readonly retryAfter: number | null) {
        super('unavailable');
        this.name = 'Unavailable';
    }
}

/**
 * The zone this computer's clock is in, for a person whose profile says
 * "automatic": without it the server takes "today" and "this week" from UTC.
 */
export function timeZoneHeader(): Record<string, string> {
    try {
        const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
        return zone ? { 'X-Timezone': zone } : {};
    } catch {
        return {};
    }
}

/** The server refused because things changed since they were shown (409). */
class Conflict extends Error {}

async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
    if (!store.workspace || !store.token) throw new Error('unauthenticated');

    const response = await fetch(`${base()}/api${path}`, {
        method,
        headers: { ...jsonHeaders, Authorization: `Bearer ${store.token}`, ...timeZoneHeader() },
        body: body === undefined ? undefined : JSON.stringify(body),
        signal: timeoutSignal(),
    }).catch(() => {
        throw new Error(t('errors.unreachable'));
    });

    if (response.status === 401) {
        store.token = '';
        session.onExpired?.();
        throw new Error('unauthenticated');
    }
    // Deliberately down, not broken: the server says so and says for how long.
    // Told apart from every other failure so the app waits rather than retries
    // and shows "is being updated" rather than an error (board #216).
    if (response.status === 503) {
        throw new Unavailable(retryAfterSeconds(response.headers.get('Retry-After')));
    }
    if (!response.ok) {
        const data = await response.json().catch(() => null);
        const message = data?.message ?? t('errors.requestFailed', { status: response.status });
        throw response.status === 409 ? new Conflict(message) : new Error(message);
    }
    if (response.status === 204) return undefined as T;

    return response.json();
}

/**
 * The device flow's unauthenticated calls. An unknown subdomain answers 404
 * ("This workspace does not exist"), and the central site redirects to its
 * signup page — neither is a JSON API, so both become a clear message.
 */
async function deviceRequest<T>(path: string, body: unknown): Promise<T> {
    const response = await fetch(`${base()}/api/device/${path}`, {
        method: 'POST',
        headers: jsonHeaders,
        body: JSON.stringify(body),
        signal: timeoutSignal(),
    }).catch(() => {
        throw new Error(t('errors.unreachable'));
    });

    const host = new URL(base()).host;
    if (response.status === 404) throw new Error(t('errors.workspaceNotFound', { host }));
    // gated workspace (trial without a card, lapsed billing, operator suspension)
    if (response.status === 402) throw new Error(t('errors.workspacePaused', { host }));
    if (response.redirected || !(response.headers.get('content-type') ?? '').includes('json')) throw new Error(t('errors.notAWorkspaceHost', { host }));
    if (!response.ok) {
        const data = await response.json().catch(() => null);
        throw new Error(data?.message ?? t('errors.unreachableStatus', { status: response.status }));
    }
    return response.json();
}

export interface DeviceStart {
    device_code: string;
    verification_url: string;
    expires_in: number;
    interval: number;
}

export type DevicePoll = { status: 'pending' } | { status: 'approved'; token: string } | { status: 'denied' | 'expired' };

export const api = {
    deviceStart: () => deviceRequest<DeviceStart>('start', { device_name: 'Zebu Desktop' }),

    /** Polls the code. denied/expired arrive with 403/410 but carry a status body, so only the body matters. */
    devicePoll: async (deviceCode: string): Promise<DevicePoll> => {
        const response = await fetch(`${base()}/api/device/poll`, {
            method: 'POST',
            headers: jsonHeaders,
            body: JSON.stringify({ device_code: deviceCode }),
            signal: timeoutSignal(),
        });
        const data = (await response.json().catch(() => ({}))) as Partial<DevicePoll & { token: string }>;
        if (data.status === 'approved' && typeof data.token === 'string') return { status: 'approved', token: data.token };
        if (data.status === 'denied' || data.status === 'expired') return { status: data.status };
        return { status: 'pending' };
    },

    /** `broadcast` is the live channel (src/live.ts reads it); absent on older workspaces. */
    me: () => request<{ name: string; email: string; broadcast?: unknown }>('GET', '/me'),
    // banked=1: stored minutes only. The app adds the running stretch itself on
    // each tick (statsFor, liveSummary); without it the server adds it too.
    timesheet: (date: string) => request<Timesheet>('GET', `/timesheet?date=${date}&banked=1`),
    /**
     * "Has the active timer changed?" — a version token and a running flag,
     * about forty bytes and one query, asked every couple of seconds in place
     * of refetching the whole timesheet.
     *
     * Null rather than throwing when it cannot be read: a workspace that
     * predates the endpoint answers 404, and the caller's job is then to carry
     * on refetching the old way rather than to treat it as an error.
     *
     * A planned outage is the exception it hands back rather than swallows —
     * "down until 21:30" and "cannot be reached" call for opposite behaviour.
     */
    pulse: async (): Promise<Pulse | Unavailable | null> => {
        try {
            const body = await request<Partial<Pulse>>('GET', '/timer/pulse');

            if (typeof body?.token !== 'string') return null;

            return {
                token: body.token,
                running: Boolean(body.running),
                maintenance: readWindow(body.maintenance),
            };
        } catch (e) {
            return e instanceof Unavailable ? e : null;
        }
    },
    summary: () => request<Summary>('GET', '/summary?banked=1'),
    /** One's own minutes a day between two dates; days with none are left out. */
    report: (from: string, to: string) => request<{ days: Record<string, number> }>('GET', `/companion/report?from=${from}&to=${to}`),
    /** An earlier day's entry is only resumed on its own day with `keep_date`; without it the server starts a fresh one today. */
    startTimer: (payload: { project_id: string; task_id?: string | null; notes?: string | null; entry_id?: string; keep_date?: boolean }) =>
        request<{ entry: Entry }>('POST', '/timer/start', payload),
    stopTimer: () => request<{ ok: boolean }>('POST', '/timer/stop'),
    /** Input seen while a timer runs; the server turns a long enough silence before it into an idle gap. */
    timerActivity: (at: string) => request<void>('POST', '/timer/activity', { at }),
    /** What to prompt about: the server holds idle for every device (see src/idle.ts). */
    idleState: (thresholdSeconds?: number) =>
        request<IdleAnswer>('GET', thresholdSeconds === undefined ? '/timer/idle' : `/timer/idle?threshold_seconds=${Math.round(thresholdSeconds)}`),
    /** `idle_seconds` is the total the prompt showed: when more is pending by now the reply is `stale` and nothing changed. */
    answerIdle: (payload: { idle_started_at: string; action: IdleAction; entry_id: string; threshold_seconds?: number; idle_seconds?: number }) =>
        request<IdleReply & { entry: Entry | null }>('POST', '/timer/idle', payload),
    updateEntry: (id: string, payload: { project_id?: string; task_id?: string | null; notes?: string | null; date?: string; minutes?: number }) =>
        request<{ entry: Entry }>('PUT', `/time/${id}`, payload),
    addEntry: (payload: { project_id: string; task_id?: string | null; date: string; minutes: number; notes?: string | null }) =>
        request<{ entry: Entry }>('POST', '/time', payload),
    /**
     * A new entry that takes its time off the running timer: both are saved, or neither.
     * `entry` is null when the question changed or was already answered (409).
     */
    addIdleEntry: async (payload: { project_id: string; task_id?: string | null; date: string; minutes: number; notes?: string | null }, ask: IdleAsk): Promise<{ entry: Entry | null }> => {
        const idle = { entry_id: ask.entryId, idle_started_at: ask.idleSince, idle_seconds: ask.seconds, threshold_seconds: ask.thresholdSeconds };
        try {
            return await request<{ entry: Entry }>('POST', '/time', { ...payload, idle });
        } catch (e) {
            if (e instanceof Conflict) return { entry: null };
            throw e;
        }
    },
    deleteEntry: (id: string) => request<{ ok: boolean }>('DELETE', `/time/${id}`),
};

/**
 * Tracked / uninvoiced totals ("4h 5m", "2d 3h", "1w 2d") with the locale's
 * unit labels. See src/duration.ts for the formatting rules.
 */
export function formatDurationHuman(minutes: number): string {
    return formatDuration(minutes, { hour: t('units.hour'), minute: t('units.minute'), day: t('units.day'), week: t('units.week') });
}

/** The idle question's length of time: "44m", "63h 20m" (never in days). */
export function formatSpan(minutes: number): string {
    return spanText(minutes, { hour: t('units.hour'), minute: t('units.minute'), day: t('units.day'), week: t('units.week') });
}

export function toDateString(d: Date): string {
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}
