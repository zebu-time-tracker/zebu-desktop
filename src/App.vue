<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core';
import { getVersion } from '@tauri-apps/api/app';
import { emitTo, listen, type UnlistenFn } from '@tauri-apps/api/event';
import { getCurrentWindow, LogicalSize } from '@tauri-apps/api/window';
import { openUrl } from '@tauri-apps/plugin-opener';
import { computed, nextTick, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import ProjectPicker from './ProjectPicker.vue';
import Hits from './Hits.vue';
import Icon from './Icon.vue';
import { listKey, step, type PickedBy } from './picker';
import SearchSelect from './SearchSelect.vue';
import { vFullText } from './fullText';
import { vTip } from './tip';
import { noWidow } from './widow';
import { readInsightsView, storeInsightsView, type InsightsView } from './insightsView';
import { readActive, runningOf, supersedes, type ActiveAnswer } from './active';
import { type EntryField, editDurationToSave, fieldAfterTask, isStartKey, newTimerPrefill, isApplePlatform, isNewEntryShortcut, isSaveShortcut, newEntryShortcutKeys, saveShortcutKeys, taskForProject } from './entryForm';
import { api, auth, CENTRAL_URL, DEFAULT_DOMAIN, DEV_WORKSPACE, elapsedMinutes, formatMinutes, formatSpan, parseDuration, resolveWorkspaceInput, session, toDateString, Unavailable, type Entry, type ProjectStats, type Summary, type Timesheet } from './api';
import { dayLabel } from './dayLabel';
import { followToday } from './today';
import { intlLocale } from './i18n';
import { parseExcludeList } from './focus';
import { activityDue, answeredAsk, askMatchesRunning, askOutdated, askStillOpen, IDLE_LATER, idleAction, idleQuestion, newEntryFrom, thresholdSeconds, type IdleAsk, type IdleDetail } from './idle';
import { draftTouched, planReopen, takeDraft, type EntryDraft, type SheetKind, type StashedDraft } from './popover';
import { liveSource, readBroadcast } from './live';
import { initialPulseState, onPulse, onPushed, onUnavailable, PULSE, refetched } from './pulse';
import {
    defaultPresetName,
    filterPresets,
    hasPreset,
    firstStartable,
    presetRows,
    presetsFor,
    PRESETS_KEY,
    readPresets,
    removePreset,
    renamePreset,
    savePreset,
    type Preset,
    type PresetRow,
} from './presets';
import { clientOf, offersLastTimer, relativeDay } from './lastTimer';
import {
    accelerator,
    assignShortcut,
    defaultShortcuts,
    formatAccelerator,
    offerChanges,
    shortcutOffer,
    SHORTCUT_ACTIONS,
    shortcutDefaultsVersion,
    superKeyName,
    type ShortcutAction,
    type ShortcutOffer,
} from './shortcuts';
import { clockSkewMs, noteServerTime, serverNow } from './clock';
import { trayEntry as describeTray } from './tray';
import { shortcutLabels, useShortcutRows } from './shortcutRows';
import { usePrefs } from './usePrefs';
import { checkForUpdates, dismissUpdate, installUpdate, maybeCheckForUpdates, noticeReplaced, restartToUpdate, updateBehind, updateCurrentVersion, updateProgress, updatePromptOpen, updateReleases, updateStatus, updateVersion } from './updater';
import { justUpdated, releasesBetween, shownReleases, type Release } from './releaseLog';
import { loadSiteReleases, siteReleases } from './siteLog';
import releases from './releases.json';
import ReleaseNotes from './ReleaseNotes.vue';
import Calendar from './Calendar.vue';
import EntryText from './EntryText.vue';
import { shownStats, withRunning } from './entryStats';
import { endedLabel } from './endedLabel';
import { takesTimeOn } from './projectDates';

const { t } = useI18n();

type View = 'connect' | 'main';

const view = ref<View>(auth.token && auth.workspace ? 'main' : 'connect');

/** A Mac, where ⌘ is the command key: which keycaps are shown, and which hotkeys come bound. */
const platformName = (navigator as Navigator & { userAgentData?: { platform?: string } }).userAgentData?.platform || navigator.platform;
const appleKeys = isApplePlatform(platformName);

// ---- preferences -----------------------------------------------------------

const prefs = usePrefs((p) => {
    invoke('set_dock_visible', { visible: p.dock }).catch(() => {});
    invoke('set_hide_on_blur', { hide: p.hideOnBlur }).catch(() => {});
    invoke('set_focus_tracking', {
        enabled: !!p.focusEnabled,
        exclude: parseExcludeList(p.focusExclude ?? ''),
        minSeconds: Number.isFinite(p.focusMinSeconds) && p.focusMinSeconds > 0 ? Math.round(p.focusMinSeconds) : 30,
    }).catch(() => {});
});

// ---- connect flow ----------------------------------------------------------

const connectState = ref<'idle' | 'waiting' | 'error'>('idle');
const connectError = ref('');
// Which workspace to talk to — remembered from the last connection so a
// re-login is one click; dev builds may prefill a local instance from .env.
const workspaceInput = ref(auth.workspace || DEV_WORKSPACE);
const connecting = ref(false);
const verificationUrl = ref('');
let pollTimer: ReturnType<typeof setInterval> | null = null;
let pollDeadline: ReturnType<typeof setTimeout> | null = null;

const stopPolling = () => {
    if (pollTimer) clearInterval(pollTimer);
    if (pollDeadline) clearTimeout(pollDeadline);
    pollTimer = pollDeadline = null;
};

const failConnect = (message: string) => {
    stopPolling();
    connectState.value = 'error';
    connectError.value = message;
};

const workspaceProblem = (reason: 'empty' | 'invalid' | 'central' | 'insecure') =>
    reason === 'central' ? t('connect.notAWorkspace') : reason === 'insecure' ? t('connect.insecureWorkspace') : t('connect.invalidWorkspace');

const connect = async () => {
    if (connecting.value) return;
    const resolved = resolveWorkspaceInput(workspaceInput.value);
    if (!resolved.ok) {
        failConnect(workspaceProblem(resolved.reason));
        return;
    }
    // a different workspace means a different token: drop the old one now so
    // a failed device flow can't leave a stale pairing behind
    if (auth.workspace !== resolved.origin) {
        auth.token = '';
        forgetLastTimer();
    }
    auth.workspace = resolved.origin;
    // show just the name when it lives under the default domain, otherwise the full host
    const host = resolved.origin.replace(/^https?:\/\//, '');
    workspaceInput.value = host.endsWith(`.${DEFAULT_DOMAIN}`) ? host.slice(0, -(DEFAULT_DOMAIN.length + 1)) : host;
    connecting.value = true;
    connectError.value = '';
    try {
        const started = await api.deviceStart();
        verificationUrl.value = started.verification_url;
        connectState.value = 'waiting';
        await openUrl(started.verification_url);

        let polling = false;
        pollTimer = setInterval(async () => {
            if (polling) return; // never overlap polls on a slow connection
            polling = true;
            try {
                const result = await api.devicePoll(started.device_code);
                if (result.status === 'approved') {
                    stopPolling();
                    auth.token = result.token;
                    connectState.value = 'idle';
                    view.value = 'main';
                    refresh();
                } else if (result.status === 'denied' || result.status === 'expired') {
                    failConnect(result.status === 'denied' ? t('connect.denied') : t('connect.expired'));
                }
            } catch {
                // transient network hiccup — the next tick tries again
            } finally {
                polling = false;
            }
        }, Math.max(2, started.interval || 3) * 1000);
        // the server forgets the code after expires_in; stop asking then
        pollDeadline = setTimeout(() => failConnect(t('connect.expired')), Math.max(30, started.expires_in || 600) * 1000);
    } catch (e: any) {
        failConnect(e.message ?? t('errors.unreachable'));
    } finally {
        connecting.value = false;
    }
};

const cancelConnect = () => {
    stopPolling();
    connectState.value = 'idle';
};

/** Back to the connect screen; `message` explains why when the app didn't choose to. */
const disconnect = (message = '') => {
    stopPolling();
    auth.token = '';
    view.value = 'connect';
    connectState.value = message ? 'error' : 'idle';
    connectError.value = message;
    idleToMove = null; // closing its sheet below is not a cancel: there is nobody to ask
    closeIdlePrompt();
    formOpen.value = false;
    // the presets themselves are kept: they are filed by workspace and come
    // back when this one is reconnected
    closePresets();
    stashedDraft.value = null; // a draft only means something on the workspace it was typed for
    closeInsights();
    me.value = null;
    syncLive(null);
    sheet.value = null;
    // a reply still in flight for the old workspace must not repopulate the pill
    resetActive();
    forgetLastTimer();
    invoke('set_tray_state', { entry: null }).catch(() => {});
};

// the workspace answered 401: the device was revoked in the browser (or the
// token is otherwise dead) — explain, rather than silently showing the login
session.onExpired = () => {
    if (view.value === 'main') disconnect(t('connect.sessionExpired'));
};

// ---- timesheet -------------------------------------------------------------

const selectedDate = ref(toDateString(new Date()));
const sheet = ref<Timesheet | null>(null);
const loading = ref(false);
const errorMessage = ref('');

const todayStr = () => toDateString(new Date());
// Held, not computed: a computed would cache yesterday's answer past midnight.
const today = ref(todayStr());
const isToday = computed(() => selectedDate.value === today.value);

/** Midnight passed since the last look: today's view follows the calendar. True when the view moved. */
const catchUpToday = (): boolean => {
    const now = todayStr();
    if (now === today.value) return false;
    const moved = followToday(selectedDate.value, today.value, now);
    today.value = now;
    if (moved === selectedDate.value) return false;
    selectedDate.value = moved;
    return true;
};

// Which entry the menubar is about, as the server last told us (src/active.ts).
// Held apart from the sheet because it is the thing two replies are ordered on:
// fetches are numbered as they start, and a reply that lost the race is thrown
// away whole rather than being allowed to put a stale week — and a stale pill —
// back on screen.
const activeAnswer = ref<ActiveAnswer<Entry> | null>(null);
let fetchSeq = 0;
/** Replies from a fetch below this belong to a session that is over. */
let fetchFloor = 0;
const resetActive = () => {
    activeAnswer.value = null;
    fetchFloor = ++fetchSeq;
};

const refresh = async () => {
    if (view.value !== 'main') return;
    catchUpToday();
    const seq = ++fetchSeq;
    loading.value = true;
    try {
        // the insights panel keeps itself in step, in its own window
        const reply = await api.timesheet(selectedDate.value);
        // a disconnect since this went out: the reply is for a workspace nobody
        // is looking at any more, and must not repopulate the pill
        if (seq < fetchFloor) return;
        // The server's clock at this reply, before anything counts against it.
        noteServerTime(reply.server_time);
        const answer = readActive<Entry>(reply, seq, todayStr());
        // a reply that was overtaken changes nothing: the one on screen is newer
        if (!supersedes(answer, activeAnswer.value)) return;
        activeAnswer.value = answer;
        sheet.value = reply;
        errorMessage.value = '';
        // A fetch is a fetch, whoever asked for it: opening the popover or
        // starting a timer pushes the five-minute backstop out too.
        pulseState = refetched(pulseState, Date.now());
    } catch (e: any) {
        if (e.message === 'unauthenticated') return; // session.onExpired already moved to the connect screen
        // A planned outage is not a failure to report as one: "Service
        // Unavailable" tells nobody anything.
        errorMessage.value = e instanceof Unavailable ? t('errors.maintenance') : e.message;
    } finally {
        loading.value = false;
    }
};

const weekDays = computed(() => {
    if (!sheet.value) return [];
    const start = new Date(sheet.value.week_start + 'T00:00:00');
    const narrowWeekday = new Intl.DateTimeFormat(intlLocale.value, { weekday: 'narrow' });
    return Array.from({ length: 7 }, (_, i) => {
        const d = new Date(start);
        d.setDate(start.getDate() + i);
        const date = toDateString(d);
        return {
            date,
            letter: narrowWeekday.format(d),
            // elapsed(), not minutes: a running timer counts up in the strip too
            minutes: (sheet.value?.entries ?? []).filter((e) => e.date === date).reduce((s, e) => s + elapsed(e), 0),
        };
    });
});

const dayEntries = computed(() => (sheet.value?.entries ?? []).filter((e) => e.date === selectedDate.value));

// The entry the menubar is about, and — the same row, by the server's rule —
// whatever is running. Everything downstream reads these two, so the pill, the
// ticking, the idle threshold and the banners cannot disagree with each other.
const activeEntry = computed(() => activeAnswer.value?.entry ?? null);
const running = computed(() => runningOf(activeEntry.value));

const headerLabel = computed(() => {
    const label = dayLabel(selectedDate.value, intlLocale.value);
    return isToday.value ? t('header.todayWithDate', { date: label }) : label;
});

const goDate = (date: string) => {
    selectedDate.value = date;
    refresh();
};

// ---- calendar ----
const calendarOpen = ref(false);
const calendarEl = ref<HTMLElement | null>(null);
const pickDay = (date: string) => {
    calendarOpen.value = false;
    if (date !== selectedDate.value) goDate(date);
};

const shiftWeek = (weeks: number) => {
    const d = new Date(selectedDate.value + 'T00:00:00');
    d.setDate(d.getDate() + weeks * 7);
    goDate(toDateString(d));
};

// ---- ticking timer + tray title -------------------------------------------

const now = ref(Date.now());
// agentic work: what the hook measured for this entry, if anything
const waitingLabel = (entry: { waiting_minutes?: number; agent_waiting?: boolean }): string => {
    if (entry.agent_waiting && !(entry.waiting_minutes ?? 0)) return t('timer.waitingNow');
    if ((entry.waiting_minutes ?? 0) > 0) return t('timer.waiting', { time: formatMinutes(entry.waiting_minutes ?? 0) }) + (entry.agent_waiting ? ' …' : '');
    return '';
};

// `now` ticks off this machine's clock; what a running timer is measured
// against is the server's. Reading `now` is what makes this recompute each
// second; `serverNow()` is what makes the answer right.
const elapsed = (entry: { minutes: number; timer_started_at: string | null }) => {
    void now.value;
    return elapsedMinutes(entry, serverNow());
};

let tick: ReturnType<typeof setInterval> | null = null;
let refreshLoop: ReturnType<typeof setInterval> | null = null;
let refreshUnlisten: UnlistenFn | null = null;
let pulseUnlisten: UnlistenFn | null = null;
let liveStateUnlisten: UnlistenFn | null = null;
let liveChangedUnlisten: UnlistenFn | null = null;
let pulseLoop: ReturnType<typeof setTimeout> | null = null;

// What the pulse knows between beats (src/pulse.ts owns every rule; this only
// carries the answer). Not a ref: nothing renders from it.
let pulseState = initialPulseState();

/**
 * One beat: ask whether the active timer changed, and refetch only if it did.
 * The old behaviour — refetch everything, every twenty seconds — is now what
 * happens when the answer moves, or once every five minutes regardless.
 */
const onPulseBeat = async () => {
    if (view.value !== 'main') return;

    const beat = await api.pulse();
    const down = beat instanceof Unavailable;
    // Down for the announced window is its own answer: wait as long as the
    // server asked, and do not refetch — the full payload would be refused
    // too, and asking for it is the hammering Retry-After exists to stop
    // (board #216).
    const decision = down
        ? onUnavailable(beat.retryAfter === null ? null : beat.retryAfter * 1_000, pulseState, Date.now())
        : onPulse(beat, pulseState, Date.now());

    pulseState = decision.state;
    if (down) errorMessage.value = t('errors.maintenance');
    if (decision.refetch) {
        await refresh();
        // the timer changed: an open idle prompt may have been answered elsewhere
        recheckIdlePrompt();
    }

    return decision.nextIn;
};

// ---- live channel ------------------------------------------------------------
//
// The workspace pushes "your timer changed" over a websocket the moment an
// entry is written (board #278), so a start in the browser reaches the pill in
// about a hundred milliseconds instead of on the next beat. Rust keeps the
// socket (src-tauri/src/live.rs); this side hands it what GET /api/me said
// and decides what to fetch, with the same state the pulse uses, so the two
// never fetch the same change twice.

/** Whether pushes are arriving right now — the pulse is only a backstop meanwhile. */
const live = ref(false);

const onLiveState = ({ live: up, gap }: { live: boolean; gap: boolean }) => {
    live.value = up;
    // back after a drop: something may have been pushed into the dark
    if (gap) refresh();
};

const onLiveChanged = async ({ token }: { token: string | null }) => {
    if (view.value !== 'main') return;
    const decision = onPushed(token, pulseState, Date.now());
    pulseState = decision.state;
    if (decision.refetch) {
        await refresh();
        // the same as after a pulse refetch: the prompt may have been answered elsewhere
        recheckIdlePrompt();
    }
};

/** Tell Rust where to subscribe — or, with null, to stop. */
let handedBroadcast = 'null';
const syncLive = (broadcast: unknown) => {
    live.value = false;
    const source = liveSource(auth.workspace, auth.token, readBroadcast(broadcast));
    handedBroadcast = JSON.stringify(source?.broadcast ?? null);
    invoke('set_live_source', { source }).catch(() => {});
};

/**
 * The block is learned at sign-in, but a menubar app runs for weeks and a
 * workspace can switch Reverb on (or rotate its key) meanwhile: while nothing
 * is subscribed, ask again on the five-minute nudge and hand Rust what changed.
 */
const relearnLive = () => {
    if (view.value !== 'main' || live.value) return;
    api.me()
        .then((u) => {
            me.value = u;
            if (JSON.stringify(readBroadcast(u.broadcast)) !== handedBroadcast) syncLive(u.broadcast);
        })
        .catch(() => {});
};

// The pill is the server's `active` entry: the running timer, or — so a timer
// stopped elsewhere leaves the work on screen rather than the idle "0:00" — the entry
// touched most recently. Not a guess made here: see src/active.ts.
const trayEntry = computed(() => activeEntry.value);

// The pill itself is painted by Rust, which ticks the elapsed time on its own
// thread (webview timers stall while the popover is hidden, so the old
// setInterval here left the menubar frozen until the icon was clicked). This
// only hands over what is on the clock, whenever that changes; the tooltip is
// rendered here so it follows the app's locale, with `{time}` left for Rust.
//
// With the start/stop hotkey bound, the tooltip names it on a second line: the
// pill's button is where the mouse starts and stops, so that is where the
// keyboard way gets noticed (board #569). On a Mac only — the Linux tray shows
// the tooltip as a menu line, which cannot take a second one.
const toggleHint = computed(() => {
    const accel = prefs.value.shortcuts.toggleTimer;
    return appleKeys && accel ? `${t('settings.shortcutToggleTimer')} (${formatAccelerator(accel)})` : '';
});
// Idle time waiting for an answer shows on the pill too, for when the prompt
// was put away: an amber pill, and the question at the top of its tooltip.
const idleQuestionTitle = () => (idleAsk.value && askMatchesRunning(idleAsk.value, running.value) ? t('idle.title', { duration: formatSpan(idleAsk.value.minutes) }) : '');
const updateTray = () => {
    invoke('set_tray_state', { entry: describeTray(trayEntry.value, t, clockSkewMs(), toggleHint.value, idleQuestionTitle()) }).catch(() => {});
};

onMounted(() => {
    tick = setInterval(() => {
        now.value = Date.now();
        if (catchUpToday() && view.value === 'main') refresh();
    }, 15000);
    // Rust nudges every 20 s (`refresh-due`) so a timer started or stopped from
    // another client shows up without a click; outside Tauri (plain-browser
    // dev) fall back to a webview interval.
    listen('refresh-due', () => {
        refresh();
        maybeCheckForUpdates(); // every six hours, by the wall clock (updateSchedule.ts)
        relearnLive();
    })
        .then((off) => (refreshUnlisten = off))
        .catch(() => (refreshLoop = setInterval(refresh, PULSE.fallback)));
    // Rust decides the pulse cadence from the clock it is already painting —
    // two seconds while something runs, thirty while nothing does — because its
    // thread keeps time while the popover is hidden and the webview's does not.
    // Outside Tauri (plain-browser dev) the beat schedules itself instead.
    listen<{ live: boolean; gap: boolean }>('live-state', (e) => onLiveState(e.payload)).then((off) => (liveStateUnlisten = off));
    listen<{ token: string | null }>('live-changed', (e) => onLiveChanged(e.payload)).then((off) => (liveChangedUnlisten = off));
    listen('pulse-due', () => onPulseBeat())
        .then((off) => (pulseUnlisten = off))
        .catch(() => {
            const beat = async () => {
                const next = (await onPulseBeat()) ?? PULSE.idle;
                pulseLoop = setTimeout(beat, next);
            };
            pulseLoop = setTimeout(beat, PULSE.idle);
        });
    now.value = Date.now();
    if (view.value === 'main') refresh();
    window.addEventListener('focus', () => {
        if (view.value === 'main') refresh();
        maybeCheckForUpdates();
        void noticeReplaced(); // a window kept open never says it became visible
    });
    listen('idle-return', () => onReturn('idle-return')).then((off) => (idleUnlisten = off));
    listen<{ at_ms: number }>('input-seen', (e) => reportActivity(e.payload.at_ms)).then((off) => (inputUnlisten = off));
    // the answer comes back from the prompt's own window, via Rust
    listen<{ choice: string; minutes?: number | null }>('idle-choice', (e) => applyIdleChoice(e.payload.choice, e.payload.minutes)).then((off) => (idleChoiceUnlisten = off));
    // the menubar pill is a play/pause button: Rust reads the running flag it
    // was last handed and sends whichever press this was (see below)
    listen('tray-toggle-timer', () => onTrayToggle()).then((off) => (trayPauseUnlisten = off));
    listen('tray-open-new-timer', () => onTrayPlay()).then((off) => (trayPlayUnlisten = off));
    // the presets hotkey, once Rust has the popover on screen (src-tauri: show_presets)
    listen('open-presets', () => openPresets()).then((off) => (presetsUnlisten = off));
    syncIdleWatch();
    // quiet launch-time update check; the prompt only appears when there is one
    setTimeout(() => checkForUpdates(false), 4000);
});
onUnmounted(() => {
    if (tick) clearInterval(tick);
    if (refreshLoop) clearInterval(refreshLoop);
    refreshUnlisten?.();
    if (pulseLoop) clearTimeout(pulseLoop);
    pulseUnlisten?.();
    liveStateUnlisten?.();
    liveChangedUnlisten?.();
    if (pollTimer) clearInterval(pollTimer);
    idleUnlisten?.();
    idleChoiceUnlisten?.();
    inputUnlisten?.();
    trayPauseUnlisten?.();
    trayPlayUnlisten?.();
    presetsUnlisten?.();
});

// ---- running-timer awareness ----------------------------------------------

// a timer running on a day other than the one being viewed
const runningElsewhere = computed(() => (running.value && running.value.date !== selectedDate.value ? running.value : null));

// the last actively managed timer, remembered across launches for one-click resume
interface LastTimer {
    entry_id: string;
    project_id: string;
    task_id: string | null;
    notes: string | null;
    project: string | null;
    task: string | null;
    client?: string | null; // absent on a timer remembered before board #411
    date: string;
    minutes?: number; // absent on a timer remembered before the time was kept
    workspace?: string; // the timer only means something on the workspace it came from
}
const lastTimer = ref<LastTimer | null>(null);
// Where today's list would be, while today has nothing in it: the earlier day's
// timer, to go on with. Once there are rows, each has its own ▶ and ■, and no
// row ever moves: a wrong one is stopped by a second click in the same place.
const showLastTimer = computed(
    () =>
        !running.value &&
        !sheet.value?.week_locked &&
        // the sheet in hand may still be another week's
        weekDays.value.some((d) => d.date === today.value) &&
        offersLastTimer(lastTimer.value?.date, selectedDate.value, today.value, dayEntries.value.length),
);
const forgetLastTimer = () => {
    lastTimer.value = null;
    try {
        localStorage.removeItem('zebu.lastTimer');
    } catch {
        /* fine */
    }
};
try {
    lastTimer.value = JSON.parse(localStorage.getItem('zebu.lastTimer') ?? 'null');
} catch {
    /* none remembered */
}
// A timer remembered on another workspace (e.g. a dev server's demo data) would
// offer to resume a project that does not exist here: drop it.
if (lastTimer.value && lastTimer.value.workspace !== auth.workspace) forgetLastTimer();
const rememberTimer = (e: Entry) => {
    // The entry carries only the project's name; its client comes from the
    // sheet's projects, or from what was remembered for the same project.
    const prior = lastTimer.value?.project_id === e.project_id ? lastTimer.value.client : null;
    lastTimer.value = {
        entry_id: e.id,
        project_id: e.project_id,
        task_id: e.task_id,
        notes: e.notes,
        project: e.project,
        task: e.task,
        client: clientOf(sheet.value?.projects, e.project_id) ?? prior ?? null,
        date: e.date,
        minutes: e.minutes,
        workspace: auth.workspace,
    };
    try {
        localStorage.setItem('zebu.lastTimer', JSON.stringify(lastTimer.value));
    } catch {
        /* fine */
    }
};
// The entry the pill shows is also the one Resume offers — the same answer, so
// the two cannot point at different work. This also flips the menubar pill as
// soon as the first timesheet loads. (Resume still refuses to back-date onto an
// older day unasked: the card offers both.)
watch(activeEntry, (entry) => {
    if (entry) rememberTimer(entry);
    updateTray();
});

// a language switch re-renders the tray tooltip right away, and so does rebinding the hotkey it names
watch([intlLocale, toggleHint], () => updateTray());

/**
 * Starting or resuming a timer jumps to the entry's day (today, for a fresh
 * timer) so the running row is on screen; act() then refreshes that day.
 */
const showEntry = async (result: Promise<{ entry: Entry }>) => {
    const { entry } = await result;
    if (entry.date !== selectedDate.value) selectedDate.value = entry.date;
};

/** An entry the sheet just put on another day: shown there, lit up, fading (board #532). */
const flashId = ref<string | null>(null);
let flashTimer: ReturnType<typeof setTimeout> | undefined;
const flashEntry = (id: string) => {
    clearTimeout(flashTimer);
    flashId.value = id;
    flashTimer = setTimeout(() => (flashId.value = null), 2000);
    nextTick(() => document.querySelector(`[data-entry="${id}"]`)?.scrollIntoView({ block: 'nearest' }));
};

// The day the last timer is from, as the card says it: "yesterday".
const lastTimerDay = computed(() => {
    void now.value;
    const last = lastTimer.value;
    const today = todayStr();
    return last ? relativeDay(last.date, today, intlLocale.value) : '';
});

// Restart the old entry itself, on its own day — what Resume does for today's.
const resumeLastTimer = () => {
    const last = lastTimer.value;
    if (!last) return;
    act(() => showEntry(api.startTimer({ project_id: last.project_id, entry_id: last.entry_id, keep_date: true })));
};

/** Going on with the old entry is time on its own day; starting it again is time today. */
const cannotResumeLast = computed(() => !!lastTimer.value && !takesTimeOn(projectById(lastTimer.value.project_id), lastTimer.value.date));
const startLastTimerAgain = () => {
    const last = lastTimer.value;
    if (!last) return;
    act(() => showEntry(api.startTimer({ project_id: last.project_id, task_id: last.task_id, notes: last.notes })));
};

// Minutes the running timer has accrued beyond the stored `minutes` the
// server summed — added to every total the timer belongs in, on each tick.
const runningExtra = computed(() => (running.value ? Math.max(0, elapsed(running.value) - running.value.minutes) : 0));

// The row shows the project's client and code above and before its name; the
// entry itself only carries the name, the rest comes from the sheet's projects.
const projectById = (id: string) => sheet.value?.projects.find((p) => p.id === id) ?? null;
const projectOf = (entry: Entry) => projectById(entry.project_id);
/** The project's code, unless Settings hides them. */
const codeOf = (projectId: string) => (prefs.value.showCodes ? projectById(projectId)?.code : null);
/** "Ended Dec 23" when that keeps a timer from being started on the project today, else ''. */
const cannotStart = (projectId: string): string => (takesTimeOn(projectById(projectId), today.value) ? '' : endedLabel(projectById(projectId), today.value));

const statsFor = (entry: Entry): ProjectStats | null => {
    const stats = sheet.value?.project_stats?.[entry.project_id];
    if (!stats) return null;
    const r = running.value;
    // Stats marked live_included hold the running time already.
    if (!r || r.project_id !== entry.project_id || !runningExtra.value || stats.live_included) return stats;
    return withRunning(stats, runningExtra.value, r.is_billable);
};
/** What a row, or the card standing for it, says about an entry. */
const entryTextProps = (entry: Entry) => ({
    project: entry.project,
    code: codeOf(entry.project_id),
    client: projectOf(entry)?.client,
    task: entry.task,
    notes: entry.notes,
    waiting: waitingLabel(entry),
    waitingNow: !!entry.agent_waiting,
    ended: entry.timer_started_at || entry.locked || sheet.value?.week_locked ? '' : cannotStart(entry.project_id),
    stats: shownStats(statsFor(entry), prefs.value),
    editable: !entry.locked && !sheet.value?.week_locked,
    projectUrl: entry.project_id ? projectUrl(entry.project_id) : null,
});
const projectUrl = (projectId: string) => `${auth.workspace}/projects/${projectId}`;

const shortDate = (d: string) => new Date(d + 'T00:00:00').toLocaleDateString(intlLocale.value, { month: 'short', day: 'numeric', year: 'numeric' });

// ---- idle detection (Harvest-style, decided by the server) ----------------
//
// The server owns idle (board #333): every device reports activity, and the
// server turns a long enough silence into a pending gap that stays until
// someone answers for it — so a night away is counted whole, and an absence
// answered on another device is not asked about again here.
//
// Rust watches the OS idle counter from a native thread (webview timers are
// throttled while the popover is hidden, and the counter does not tick through
// sleep) and says two things: `input-seen`, at most once a minute while a timer
// runs, which is reported as activity; and `idle-return`, when input resumes
// after a pause (or the machine wakes), which is answered by asking the server
// what to prompt about — before reporting the activity that ends the absence.
// App launch with a timer running asks too. Every rule is in src/idle.ts.
//
// The prompt is a window of its own (it used to be a callout in this DOM,
// which the window frame clipped); its four answers come back as an
// `idle-choice` event, and what they mean stays here.

// A shallowRef, not a ref (board #513): presentIdlePrompt checks the prompt is
// still the one it was asked to show by identity, and a ref hands back a
// reactive proxy that is never === the object put in — so every prompt since
// 0.1.8 stopped there, before the window was ever asked for.
const idleAsk = shallowRef<IdleAsk | null>(null);
/** Every total handed to the prompt since it opened: an answer may be to an earlier one (answeredAsk). */
let shownAsks: IdleAsk[] = [];
/** The prompt was put away with its x: the question stands, and comes back when the popover is next opened or its total grows. */
let idleLater = false;
/**
 * The question points at the running row, so nothing that puts itself up (the
 * hotkeys offer, the update prompt) may cover the list. True from the moment
 * the question is shown until the popover is next opened with none waiting,
 * so an answer does not uncover them while the popover goes away.
 */
const listHeld = ref(false);
let idleUnlisten: UnlistenFn | null = null;
let idleChoiceUnlisten: UnlistenFn | null = null;
let inputUnlisten: UnlistenFn | null = null;
/** Numbers each idle request, so a reply that was overtaken (or outlived its prompt) is dropped. */
let idleSeq = 0;
/** An idle check on its way: activity waits for it, so the server is asked before the absence ends. */
let idleCheck: Promise<unknown> | null = null;
let activitySentAt: number | null = null;
let launchChecked = false;

const idleThreshold = () => (prefs.value.idleEnabled ? Math.max(1, prefs.value.idleMinutes) : null);

// Rust watches input only while a timer runs.
const syncIdleWatch = () => {
    invoke('set_idle_watch', { watch: !!running.value }).catch(() => {});
};
watch(() => running.value?.id ?? null, syncIdleWatch);

/**
 * The running entry's stop button, once it is on screen. Switching day starts
 * a fetch, so the row the prompt points at may still be on its way; give it a
 * moment rather than anchoring to nothing.
 */
const runningStopButton = async (timeoutMs = 1500): Promise<HTMLElement | null> => {
    const deadline = Date.now() + timeoutMs;
    for (;;) {
        await nextTick();
        const button = document.querySelector<HTMLElement>('.entry.running .entry-btn.stop');
        if (button) return button;
        if (Date.now() > deadline) return null;
        await new Promise((resolve) => setTimeout(resolve, 50));
    }
};

/** Report input to the server: at most once a minute, and never ahead of a pending idle check. */
const reportActivity = async (atMs: number) => {
    if (idleCheck) await idleCheck;
    if (view.value !== 'main' || !running.value || !activityDue(activitySentAt, Date.now())) return;
    activitySentAt = Date.now();
    // the input happened on this machine's clock; the server measures on its own
    const at = new Date(Math.min(serverNow(), atMs - clockSkewMs())).toISOString();
    api.timerActivity(at).catch(() => {});
};

/** One step of the idle trail (board #513), into idle.log next to the app's other logs. */
const trail = (line: string) => {
    invoke('idle_trail', { line }).catch(() => {});
};

/**
 * Ask the server whether the absence that just ended is worth a prompt, and
 * show it if so. With a prompt already open the server is asked all the same:
 * the person may have gone away again without answering, and the prompt then
 * has to show the new total, not the one it opened with.
 */
const askServerAboutIdle = async (why: string): Promise<boolean> => {
    const open = idleAsk.value;
    if (view.value !== 'main' || !running.value) {
        trail(`ask ${why} skipped view=${view.value} running=${!!running.value} open=${!!open}`);
        return true;
    }
    const seq = ++idleSeq;
    // read once: the total and the threshold it was asked with go together,
    // even when the setting changes while the request is out
    const threshold = idleThreshold();
    const answer = await api.idleState(threshold === null ? undefined : thresholdSeconds(threshold)).catch((e) => {
        trail(`ask ${why} failed ${e instanceof Error ? e.message : String(e)}`);
        return null;
    });
    if (!answer) return false; // the server could not be asked: nothing is known
    if (seq !== idleSeq || idleAsk.value !== open) return true;
    // The prompt on screen was answered somewhere else, or its timer changed:
    // it goes, whatever else this answer says. (A recheck that would have
    // closed it may have been set aside by this very request.)
    const standing = open && askStillOpen(open, answer) ? open : null;
    if (open && !standing) closeIdlePrompt();
    const ask = idleQuestion(answer, running.value, threshold);
    trail(
        `ask ${why} answer idle_s=${answer.idle_seconds} pending=${answer.pending} absences=${answer.absences ?? '-'} same_entry=${answer.entry_id === running.value?.id} threshold=${threshold} prompt=${!!ask} open=${!!open}`,
    );
    if (!ask) return true;
    if (standing && !askOutdated(standing, ask)) return true; // the prompt on screen already says this
    presentIdlePrompt(ask);
    return true;
};

/** The person is back (input after a pause, wake, or launch): ask first, then report the input. */
const onReturn = (why = 'return') => {
    trail(`return ${why} running=${!!running.value}`);
    if (!running.value) return;
    const check = askServerAboutIdle(why).finally(() => {
        if (idleCheck === check) idleCheck = null;
    });
    idleCheck = check;
    reportActivity(Date.now());
};

/** `again`: a question put away earlier, shown because the popover opened. The person is at work, so what they have open stays. */
const presentIdlePrompt = async (ask: IdleAsk, again = false) => {
    idleAsk.value = ask;
    idleLater = false;
    listHeld.value = true;
    shownAsks = [...shownAsks, ask].slice(-8);
    if (view.value !== 'main') view.value = 'main';
    // open the list first: the prompt hangs from the running row, which only
    // sits where it should point once the window has moved
    await invoke('open_popover').catch(() => {});
    // The user has been away from the machine, so nothing laid over the
    // timesheet is still what they are doing — and an open sheet would cover
    // the ■ the prompt is about to be anchored to. Rust's `popover-visible`
    // covers the popover having been hidden; this covers it having been up.
    if (!again) settleAfterAbsence(Number.POSITIVE_INFINITY);
    // the prompt hangs from the running entry, so show the day it lives on
    // (a timer left running overnight sits on yesterday) and bring it into view
    if (running.value && running.value.date !== selectedDate.value) goDate(running.value.date);
    const button = await runningStopButton();
    trail(`present minutes=${ask.minutes} anchor=${!!button}`);
    if (idleAsk.value !== ask) return; // closed while the row was on its way
    button?.scrollIntoView({ block: 'nearest' });
    // Hand Rust that button's rect in CSS pixels: it places the prompt window
    // against it, or under the menubar icon when there is nothing to point at.
    const rect = button?.getBoundingClientRect();
    const anchor = rect ? { x: rect.left, y: rect.top, width: rect.width, height: rect.height } : null;
    const detail: IdleDetail = { since: ask.idleSince, until: ask.until, absences: ask.absences };
    invoke('show_idle_prompt', { minutes: ask.minutes, anchor, detail }).catch(() => {});
};

/** Answered somewhere else, stopped, or switched: the question no longer stands. */
const closeIdlePrompt = () => {
    if (!idleAsk.value) return;
    idleAsk.value = null;
    shownAsks = [];
    idleSeq++;
    invoke('close_idle_prompt').catch(() => {});
};

// the pill is amber exactly while a question waits
watch(idleAsk, () => updateTray());

/** After the timer changed (pulse, live update): ask again whether the open prompt still stands. */
const recheckIdlePrompt = async () => {
    const ask = idleAsk.value;
    if (!ask) return;
    if (!askMatchesRunning(ask, running.value)) return closeIdlePrompt();
    const seq = ++idleSeq;
    const answer = await api.idleState(ask.thresholdSeconds).catch(() => null);
    if (!answer || seq !== idleSeq || idleAsk.value !== ask) return;
    if (!askStillOpen(ask, answer)) return closeIdlePrompt();
    // still the same question, but with more in it: show the new total, under
    // the threshold this question was asked with (the setting may have changed)
    const fresh = idleThreshold() === null ? null : idleQuestion(answer, running.value, ask.thresholdSeconds / 60);
    if (fresh && askOutdated(ask, fresh)) presentIdlePrompt(fresh);
};
// the timesheet alone can say the prompt is stale: the timer stopped or changed
watch(
    () => [running.value?.id ?? null, running.value?.timer_started_at ?? null],
    () => {
        if (idleAsk.value && !askMatchesRunning(idleAsk.value, running.value)) closeIdlePrompt();
    },
);
// launch with a timer running counts as coming back
watch(
    () => running.value?.id ?? null,
    (id) => {
        if (id && !launchChecked) {
            launchChecked = true;
            onReturn('launch');
        }
    },
);

/** The question whose time the open sheet will move into a new entry; null for any other sheet. */
let idleToMove: IdleAsk | null = null;

/** Saving that sheet: stop the timer and take the time off it. False when the question no longer stands as shown. */
const takeIdleTime = async (ask: IdleAsk): Promise<boolean> => {
    const reply = await api.answerIdle({
        idle_started_at: ask.idleSince,
        action: 'discard_new_entry',
        entry_id: ask.entryId,
        threshold_seconds: ask.thresholdSeconds,
        idle_seconds: ask.seconds,
    });
    if (!reply.applied) return false;
    idleToMove = null; // taken: another try at saving only adds the entry
    closeIdlePrompt();
    return true;
};

/** One of the prompt's four buttons, or its x. Every answer goes to the server, "Ignore and continue timing" included. */
const applyIdleChoice = async (choice: string, shownMinutes?: number | null) => {
    // put away, not answered: nothing is sent, and the pill and the row stay amber
    if (choice === IDLE_LATER) {
        idleLater = true;
        invoke('hide_popover').catch(() => {});
        return;
    }
    // the question the button was pressed on, which a newer total may already have replaced here
    const latest = idleAsk.value;
    // The sheet for a new entry only opens here: the question stays open, and
    // is answered when that entry is saved (submitForm). Cancel changes nothing.
    if (idleAction(choice) === 'discard_new_entry') {
        if (!latest) return void invoke('hide_popover').catch(() => {});
        const add = newEntryFrom(latest);
        openForm({ date: add.date, duration: formatMinutes(add.minutes) });
        idleToMove = latest;
        loggingIdle.value = true;
        idleLater = true;
        return;
    }
    const ask = answeredAsk(shownAsks, latest, shownMinutes);
    idleAsk.value = null;
    shownAsks = [];
    idleSeq++;
    const action = idleAction(choice);
    // the popover only opened for this question: tuck it away again — through
    // Rust, so it is one hide like any other and the window says it went away.
    invoke('hide_popover').catch(() => {});
    if (!ask) return;
    try {
        const reply = await api.answerIdle({
            idle_started_at: ask.idleSince,
            action,
            entry_id: ask.entryId,
            threshold_seconds: ask.thresholdSeconds,
            idle_seconds: ask.seconds,
        });
        // More is pending than this prompt said (it stayed open through
        // another absence): the server changed nothing. Ask about all of it.
        if (reply.stale) {
            trail(`answer ${action} stale shown_s=${ask.seconds}`);
            // If the server cannot be asked just now, the question goes back
            // up with the newest total known here, so the absence keeps its prompt.
            // Only while still signed in with the same timer running: a
            // failed request may be the session ending.
            const restore = latest ?? ask;
            if (!(await askServerAboutIdle('stale')) && !idleAsk.value && view.value === 'main' && askMatchesRunning(restore, running.value)) presentIdlePrompt(restore);
            return;
        }
        await refresh();
        updateTray();
    } catch {
        // the next refresh will show the true state either way
    }
};

// ---- actions ---------------------------------------------------------------

const act = async (fn: () => Promise<unknown>, failed: (message: string) => void = (message) => (errorMessage.value = message)) => {
    try {
        await fn();
        await refresh();
        updateTray();
    } catch (e: any) {
        failed(e.message === 'unauthenticated' ? '' : e.message);
    }
};

const stopTimer = () => act(() => api.stopTimer());
const resumeEntry = (id: string, projectId: string) => act(() => showEntry(api.startTimer({ project_id: projectId, entry_id: id })));

const deleteFromSheet = () => {
    const id = editingEntry.value?.id;
    formOpen.value = false;
    editingEntry.value = null;
    if (id) act(() => api.deleteEntry(id));
};

// ---- new entry form --------------------------------------------------------

const formOpen = ref(false);
const entryFormEl = ref<HTMLElement | null>(null);
const editingEntry = ref<Entry | null>(null);
const notesEl = ref<HTMLTextAreaElement | null>(null);
const durationEl = ref<HTMLInputElement | null>(null);
const projectPicker = ref<InstanceType<typeof ProjectPicker> | null>(null);
const taskPicker = ref<{ open: () => void; focus: () => void } | null>(null);
const dateEl = ref<HTMLInputElement | null>(null);
const autosizeNotes = () => {
    const el = notesEl.value;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(el.scrollHeight, 120)}px`;
};
const form = ref<EntryDraft>({ project_id: '', task_id: '', notes: '', duration: '', date: '' });
const formProject = computed(() => sheet.value?.projects.find((p) => p.id === form.value.project_id));
/** The day the sheet's time is for. */
const formDay = computed(() => form.value.date || selectedDate.value);
/** A project that takes no time on the day cannot be saved to; an entry already there can still be changed. */
const canSubmit = computed(() => {
    const { project_id } = form.value;
    if (!project_id) return false;
    const old = editingEntry.value;
    return takesTimeOn(formProject.value, formDay.value) || (old?.project_id === project_id && old.date === formDay.value);
});
const formTasks = computed(() => formProject.value?.tasks ?? []);
// What the duration field reads as, shown on the Log button ("Log 1:03" for
// "1h3") so a shorthand is confirmed before it is saved; null while it
// doesn't parse.
const typedMinutes = computed(() => (form.value.duration.trim() ? parseDuration(form.value.duration) : null));
const taskName = (task: { name: string }) => task.name;
// A pick moves on to the next field that needs an answer (board #501): project,
// Return, task, Return, and a new timer is at its notes, where one more Return
// starts it. Tab keeps to the order on the sheet (board #569), so the date and
// duration are a Tab away. A project without tasks has no task to ask for.
// ⇧Tab in the task search goes back to the project's.
const sheetState = () => ({ editing: !!editingEntry.value, today: form.value.date === todayStr(), duration: form.value.duration });
const onProjectPicked = (by: PickedBy) => {
    form.value.task_id = taskForProject(formTasks.value, form.value.task_id);
    if (!formTasks.value.length) return onTaskPicked(by);
    nextTick(() => taskPicker.value?.open());
};
const onTaskPicked = (by: PickedBy) => {
    const field = by === 'tab' ? 'date' : fieldAfterTask(sheetState());
    nextTick(() => ({ date: dateEl, duration: durationEl, notes: notesEl })[field].value?.focus());
};
const onNotesKeydown = (e: KeyboardEvent) => {
    if (!isStartKey(e, form.value.notes, sheetState())) return;
    e.preventDefault();
    if (canSubmit.value) submitForm();
};
let openedDuration = ''; // the prefill — only a changed duration rebases a live timer
/** Said inside the sheet, where the person is looking, rather than on the list behind it. */
const formError = ref('');
/** The sheet holds idle time (`idleToMove`): it logs an entry and never starts a timer. */
const loggingIdle = ref(false);
// ⌘↵ / Ctrl+↵ saves the sheet from any field (board #398); the keycap in the button says so.
/** A bound hotkey as this platform writes it: ⇧⌘S on a Mac, Ctrl+Shift+S on Windows. */
const shortcutText = (accel: string): string => formatAccelerator(accel, appleKeys ? undefined : { ctrl: t('form.ctrlKey'), super: superKeyName(platformName) });
const saveKeys = computed(() => saveShortcutKeys(appleKeys, t('form.ctrlKey')));
const onSheetKeydown = (e: KeyboardEvent) => {
    if (!isSaveShortcut(e, appleKeys)) return;
    e.preventDefault();
    if (canSubmit.value) submitForm();
};
// The whole sheet as it was prefilled, so "did the user type anything?" is a
// comparison rather than a guess (see popover.ts).
let openedForm: EntryDraft = { project_id: '', task_id: '', notes: '', duration: '', date: '' };
/** A new entry the user had started when the popover went away for good; the next ＋ hands it back. */
const stashedDraft = ref<StashedDraft | null>(null);
/** Whether the sheet on screen is that draft, so it can say where it came from. */
const draftRestored = ref(false);
watch(formOpen, (open) => {
    if (!open) {
        draftRestored.value = false;
        loggingIdle.value = false;
        // cancelled: nothing was moved, so the question is asked again
        const ask = idleToMove;
        idleToMove = null;
        if (ask && idleAsk.value === ask && view.value === 'main') presentIdlePrompt(ask);
    }
    formError.value = '';
});

/** The new-entry sheet; `prefill` is what the app already knows (the idle prompt's "add as new entry"). */
const openForm = (prefill?: Partial<Pick<EntryDraft, 'date' | 'duration'>>) => {
    editingEntry.value = null;
    idleToMove = null;
    loggingIdle.value = false;
    openedDuration = '';
    openedForm = { ...newTimerPrefill(sheet.value?.projects ?? [], lastTimer.value, prefill?.date ?? selectedDate.value), notes: '', duration: '', date: selectedDate.value, ...prefill };
    // work typed before the popover was put away comes back rather than being
    // lost — unless the sheet opens for something else, which it would cover
    const draft = prefill ? null : takeDraft(stashedDraft.value, Date.now());
    if (!prefill) stashedDraft.value = null;
    draftRestored.value = !!draft;
    form.value = { ...(draft ?? openedForm) };
    formOpen.value = true;
    nextTick(() => {
        autosizeNotes();
        // Land in the project search, so a new timer is "＋, type, Enter" with
        // no click in between (board card #146). Not for a restored draft:
        // that sheet already holds a project the user picked, and covering it
        // with an empty search box would read as having lost it.
        if (!draftRestored.value) projectPicker.value?.open();
    });
};

// field: what was clicked on the row, so the sheet opens ready to change it
// (the time: board #520)
const openEdit = (entry: Entry, field?: EntryField) => {
    if (entry.locked || sheet.value?.week_locked) return;
    editingEntry.value = entry;
    idleToMove = null;
    openedDuration = formatMinutes(elapsed(entry));
    openedForm = {
        project_id: entry.project_id,
        task_id: entry.task_id ?? '',
        notes: entry.notes ?? '',
        duration: openedDuration,
        date: entry.date,
    };
    draftRestored.value = false;
    form.value = { ...openedForm };
    formOpen.value = true;
    nextTick(() => {
        autosizeNotes();
        if (field === 'project') projectPicker.value?.open();
        if (field === 'task') taskPicker.value?.open();
        if (field === 'notes') notesEl.value?.focus();
        if (field === 'duration') {
            durationEl.value?.focus(); // WebKit's select() does not bring the cursor along
            durationEl.value?.select();
        }
    });
};

const saveForm = async () => {
    const minutes = form.value.duration ? parseDuration(form.value.duration) : null;
    const payload = {
        project_id: form.value.project_id,
        task_id: form.value.task_id || null,
        notes: form.value.notes || null,
    };
    // the time away needs an entry to go to: without a duration this would start a timer instead
    if (idleToMove && !(minutes !== null && minutes > 0)) {
        formError.value = t('form.durationError');
        return;
    }
    const moving = idleToMove;
    if (moving && !moving.entryTakesIdle && !(await takeIdleTime(moving))) {
        formError.value = t('idle.changed');
        return;
    }
    if (editingEntry.value) {
        // an untouched duration means "leave the clock alone"; a running
        // timer's 0:00 is its clock, not a duration to refuse (board #398)
        const checked = editDurationToSave({ typed: form.value.duration, opened: openedDuration, running: !!editingEntry.value.timer_started_at });
        if (!checked.ok) {
            formError.value = t('form.durationError');
            return;
        }
        formError.value = '';
        const { entry } = await api.updateEntry(editingEntry.value.id, {
            ...payload,
            date: form.value.date,
            ...(checked.minutes !== null ? { minutes: checked.minutes } : {}),
        });
        // moved to another day: follow it there (board #532)
        if (entry.date !== selectedDate.value) {
            selectedDate.value = entry.date;
            await refresh();
            flashEntry(entry.id);
        }
    } else if (minutes !== null && minutes > 0) {
        const fields = { ...payload, date: form.value.date || selectedDate.value, minutes };
        const { entry } = await (moving?.entryTakesIdle ? api.addIdleEntry(fields, moving) : api.addEntry(fields));
        if (!entry) {
            formError.value = t('idle.changed');
            return;
        }
        if (moving?.entryTakesIdle) {
            idleToMove = null;
            closeIdlePrompt();
        }
        if (entry.date !== selectedDate.value) {
            selectedDate.value = entry.date;
            await refresh();
            flashEntry(entry.id);
        }
    } else {
        await showEntry(api.startTimer(payload));
    }
    formOpen.value = false;
    editingEntry.value = null;
};

/** A second Return while the first is on its way must not start a second timer. */
let submitting = false;
const submitForm = () => {
    if (submitting) return;
    submitting = true;
    // a refusal is said in the sheet, which covers the list's own error line
    return act(
        () => saveForm().finally(() => (submitting = false)),
        (message) => ((formOpen.value ? formError : errorMessage).value = message),
    );
};

// ---- the menubar pill as a play/pause button -------------------------------
//
// Clicking the tray icon presses play/pause on the timer instead of opening
// the popover (board card #34). Rust owns the click and the running flag it
// was last handed by updateTray(), but not the API — so it sends one of two
// events and this window does the work, with the same calls the list's own ■
// and ＋ buttons make. Secondary click still toggles the popover, so the week,
// insights and settings stay reachable without stopping the clock.

let trayPauseUnlisten: UnlistenFn | null = null;
let trayPlayUnlisten: UnlistenFn | null = null;
/** The presets hotkey's event; the list itself lives in the presets section below. */
let presetsUnlisten: UnlistenFn | null = null;

const showPopover = () => invoke('open_popover').catch(() => {});
/** A start or stop that failed with the popover put away: its error is only readable in the window. */
const showFailure = () => {
    if (errorMessage.value) showPopover();
};

/**
 * The pill's play/pause button, opening nothing when it works: the stop the
 * running entry's ■ performs, or — on a paused pill — the ▶ of the entry the
 * pill shows.
 */
const onTrayToggle = () => {
    if (running.value) {
        stopTimer().then(showFailure);
        return;
    }
    // Nothing this press can start: the connect screen, or a week the server
    // has locked. The press comes from the hotkey as often as from the pill,
    // with another app in front, and a key that does nothing reads as a key
    // that is broken — so the window comes up and shows why (board #569).
    if (view.value !== 'main' || sheet.value?.week_locked) {
        showPopover();
        return;
    }
    // the pill's ▶ acts on the entry the pill is showing — the same `active`
    const paused = activeEntry.value;
    // No entry after all (Rust's view of the pill can be a beat behind this
    // window's), or one that has been invoiced and cannot run again: the
    // new-entry sheet, as on the idle "0:00" pill.
    if (!paused || paused.locked) {
        showPopover();
        openForm();
        return;
    }
    resumeEntry(paused.id, paused.project_id).then(showFailure);
};

/** The idle pill ("0:00"): nothing to resume, so land in the same new-entry sheet the ＋ button opens. */
const onTrayPlay = () => {
    // Rust has already shown the popover; on the connect screen, or a week the
    // server has locked, that is all there is to offer — there is nothing to
    // start a timer against.
    if (view.value !== 'main' || sheet.value?.week_locked) return;
    openForm();
};

// ---- popovers --------------------------------------------------------------

// Settings are a window of their own (src/Settings.vue, board #627): the gear,
// ⌘, and the menu bar item's menu all end in the same call.
const openSettings = () => invoke('open_settings', { tab: null }).catch(() => {});

// Window height per state. The connect screen is a compact fixed card. The
// timesheet sizes itself to the day (fitPopover): the entries list gets room
// for 3.5 to 5.5 rows and only scrolls past that — the half row peeking out at
// the bottom is the cue that there is more. Insights is a window of its own
// (src/Insights.vue), so nothing else resizes this one.
const mainEl = ref<HTMLElement | null>(null);
const entriesEl = ref<HTMLElement | null>(null);
// A row as last measured, for days with no rows of their own to measure. The
// initial guess is a row with its project-stats line; it is replaced by the
// real thing the first time a day with entries is shown.
let rowHeight = 70;
let lastFit = '';

/** Height of an element including its vertical margins (the banners have some). */
const outerHeight = (el: Element) => {
    const style = getComputedStyle(el);
    return el.getBoundingClientRect().height + parseFloat(style.marginTop) + parseFloat(style.marginBottom);
};

/** The "What's new" sheet, and the "Updated to X" note in the footer that leads to it (see "what's new" below). */
const releaseLogOpen = ref(false);
const updatedNote = ref(false);
/** Whichever sheet is showing release notes: that one, or the update prompt. */
const notesSheetEl = ref<HTMLElement | null>(null);

/**
 * Measure what is on screen and let Rust size the window: the chrome around
 * the list (header, week strip, banners, footer — whatever is there right now),
 * the average entry row, how many rows the day has, what else sits in the
 * list, and the floor an open sheet sets. Rust owns the 3.5–5.5 row clamp and
 * the screen fit (`fit_popover`).
 */
const fitPopover = async () => {
    await nextTick();
    const main = mainEl.value;
    const list = entriesEl.value;
    if (view.value !== 'main' || !main || !list) return;
    const rows = Array.from(list.querySelectorAll<HTMLElement>('.entry'));
    if (rows.length) rowHeight = rows.reduce((sum, row) => sum + row.getBoundingClientRect().height, 0) / rows.length;
    // in-flow siblings of the list; the popovers and sheets are absolute overlays
    const chrome = Array.from(main.children)
        .filter((el) => el !== list && getComputedStyle(el).position !== 'absolute')
        .reduce((sum, el) => sum + outerHeight(el), 0);
    // non-row content inside the list: an error or locked-week note above the
    // rows, any padding below them (the empty-day placeholder fills whatever
    // height the list gets, so it does not count)
    const extra =
        Array.from(list.children)
            .filter((el) => !el.classList.contains('entry') && !el.classList.contains('empty'))
            .reduce((sum, el) => sum + outerHeight(el), 0) + parseFloat(getComputedStyle(list).paddingBottom);
    const floor = Math.max(calendarEl.value ? calendarEl.value.offsetTop + calendarEl.value.offsetHeight + 8 : 0, formOpen.value && entryFormEl.value ? entryFormEl.value.scrollHeight + 34 : 0, notesSheetEl.value ? notesSheetEl.value.scrollHeight + 34 : 0);
    // The last timer's card says all an empty today has to say: no blank list
    // under it, unless something opened over the window needs the room.
    const compact = showLastTimer.value && !presetsOpen.value && !offerShown.value;
    const key = [chrome, rowHeight, rows.length, extra, floor, Number(compact)].map((n) => Math.round(n * 10)).join('|');
    if (key === lastFit) return; // nothing that affects the height has changed
    lastFit = key;
    invoke('fit_popover', { chrome, row: rowHeight, entries: rows.length, extra, floor, compact }).catch(() => {});
};

watch(
    view,
    (v) => {
        if (v === 'main') {
            fitPopover();
            return;
        }
        try {
            getCurrentWindow()
                .setSize(new LogicalSize(475, 240)) // MAIN_WIDTH in lib.rs
                .catch(() => {});
        } catch {
            // not inside Tauri (plain-browser vite dev) — nothing to resize
        }
    },
    { immediate: true },
);
// Every refresh replaces `sheet`, so this covers entries coming and going, a
// timer starting or stopping, the running-elsewhere and resume banners, a
// locked week and the stats lines; the rest changes the chrome or row text.
watch([sheet, lastTimer, showLastTimer, errorMessage, loading, intlLocale, releaseLogOpen, updatePromptOpen, listHeld, formOpen, formError, draftRestored, calendarOpen, () => prefs.value.showCodes, () => prefs.value.showUninvoiced, () => prefs.value.showAmounts, () => prefs.value.showBudgets, () => form.value.notes], fitPopover, { flush: 'post' });

// who's signed in: only the live socket's block is read from it here
const me = ref<{ name: string; email: string; broadcast?: unknown } | null>(null);

// ---- what's new ------------------------------------------------------------
//
// The release notes (src/releaseLog.ts) are in the Settings window, beside the
// update check, and open here from a note in the footer after an update. That
// note is not a sheet on purpose, nor is an update on offer: the popover may have been opened to type a
// new timer, and news must not take the keyboard from it.

const SEEN_VERSION_KEY = 'zebu.seenVersion';
const releaseLog = computed<Release[]>(() => shownReleases(siteReleases.value, updateReleases.value, releases));
/** What the update on offer would bring; empty when the manifest has no notes. */
const offeredReleases = computed(() => releasesBetween(releaseLog.value, updateCurrentVersion.value, updateVersion.value));

watch(updateVersion, (version) => {
    if (version) void loadSiteReleases();
});

const openReleaseLog = () => {
    updatedNote.value = false;
    releaseLogOpen.value = true;
    void loadSiteReleases();
};

const appVersion = ref('');
watch(appVersion, (version) => {
    if (!version) return;
    try {
        updatedNote.value = justUpdated(localStorage.getItem(SEEN_VERSION_KEY), version, !!localStorage.getItem('zebu.token'));
        localStorage.setItem(SEEN_VERSION_KEY, version);
    } catch {
        /* private mode: nothing to compare with */
    }
});
getVersion()
    .then((v) => (appVersion.value = v))
    .catch(() => {});

watch(
    view,
    (v) => {
        if (v === 'main' && !me.value) {
            api.me()
                .then((u) => {
                    me.value = u;
                    syncLive(u.broadcast);
                })
                .catch(() => {});
        }
    },
    { immediate: true },
);
// ---- insights --------------------------------------------------------------
//
// The stats, the uninvoiced breakdown and the charts have their own window
// (src/Insights.vue, opened by Rust) — this popover is 380x330 and had to
// scroll them inside an overlay. Insights and Focus each have a header button
// and share that window. Only the buttons' pressed state lives here; Rust says when the panel goes away by itself (focus left the app, the
// menubar icon was clicked), so the buttons never lie about it.

const insightsOpen = ref<InsightsView | null>(null);
let insightsUnlisten: UnlistenFn | null = null;

const toggleInsights = async (view: InsightsView) => {
    closePresets();
    const shown = insightsOpen.value;
    storeInsightsView(view);
    if (shown && shown !== view) {
        insightsOpen.value = view;
        emitTo('insights', 'insights-show').catch(() => {}); // already up: it changes to the other one
        return;
    }
    insightsOpen.value = (await invoke<boolean>('toggle_insights').catch(() => false)) ? view : null;
};
/** Off until it is turned on in Settings, which is where the button leads meanwhile. */
const toggleFocus = () => (prefs.value.focusEnabled ? toggleInsights('focus') : invoke('open_focus_settings').catch(() => {}));

const closeInsights = () => {
    insightsOpen.value = null;
    invoke('close_insights').catch(() => {});
};

onMounted(() => {
    storeInsightsView('summary');
    listen<boolean>('insights-visible', (e) => {
        // opened by a hotkey or the menu, which say Insights, it is the summary
        if (!e.payload) storeInsightsView('summary');
        insightsOpen.value = e.payload ? (insightsOpen.value ?? readInsightsView(prefs.value.focusEnabled)) : null;
    }).then((off) => (insightsUnlisten = off));
});
onUnmounted(() => insightsUnlisten?.());

// ---- focus tracking --------------------------------------------------------
//
// Board card #401. Rust records which app and window were in front into a
// local file (src-tauri/src/focus.rs); the Focus view of the Insights window shows the day
// and suggests entries, and the Settings window holds the opt-in. This window
// owns only the new-entry sheet a suggestion opens, prefilled but not saved.

// What the Settings window and the menu bar item's menu cannot do themselves:
// this window owns the session and the live socket.
const settingsUnlisten: UnlistenFn[] = [];
onMounted(() => {
    listen('settings-disconnect', () => disconnect()).then((off) => settingsUnlisten.push(off));
    listen('settings-opened', () => emitTo('settings', 'live-state', live.value).catch(() => {})).then((off) => settingsUnlisten.push(off));
    listen('open-dashboard', () => openUrl(auth.workspace || CENTRAL_URL).catch(() => {})).then((off) => settingsUnlisten.push(off));
});
watch(live, (up) => emitTo('settings', 'live-state', up).catch(() => {}));
onUnmounted(() => settingsUnlisten.forEach((off) => off()));

let focusLogUnlisten: UnlistenFn | null = null;
let focusLoggedUnlisten: UnlistenFn | null = null;
/** A suggestion from the Focus tab: the sheet opens filled in, and nothing is saved until Log. */
const openFocusSuggestion = (d: { project_id: string; task_id: string | null; minutes: number; notes: string }) => {
    if (view.value !== 'main' || sheet.value?.week_locked) return;
    closePresets();
    const open = takesTimeOn(projectById(d.project_id), todayStr());
    const draft: EntryDraft = { project_id: open ? d.project_id : '', task_id: (open && d.task_id) || '', notes: d.notes, duration: formatMinutes(d.minutes), date: toDateString(new Date()) };
    editingEntry.value = null;
    idleToMove = null;
    openedDuration = '';
    openedForm = { ...draft };
    draftRestored.value = false;
    form.value = { ...draft };
    formOpen.value = true;
    nextTick(autosizeNotes);
};
onMounted(() => {
    listen<{ project_id: string; task_id: string | null; minutes: number; notes: string }>('focus-log', (e) => openFocusSuggestion(e.payload)).then((off) => (focusLogUnlisten = off));
    // the Focus tab logged an entry itself: show it now rather than at the next pulse
    listen('focus-logged', () => refresh()).then((off) => (focusLoggedUnlisten = off));
});
onUnmounted(() => {
    focusLogUnlisten?.();
    focusLoggedUnlisten?.();
});

// ---- presets ---------------------------------------------------------------
//
// A preset is a saved starting point for a timer — a project and a task, the
// client coming along with the project the way the picker already groups it.
// The ☆ beside ＋ opens the list, the entry sheet saves what it is showing
// into it, and a row starts that timer in one press.
//
// They live in localStorage next to the preferences (src/presets.ts says why,
// and holds every rule worth testing); this file only wires the list up to the
// popover. A preset belongs to the workspace it was saved on, so the list is
// `presetsFor(auth.workspace)` and never offers a project this workspace has
// never heard of.

const presets = ref<Preset[]>([]);
try {
    presets.value = readPresets(JSON.parse(localStorage.getItem(PRESETS_KEY) ?? '[]'));
} catch {
    /* none saved, or storage we can't read */
}
watch(
    presets,
    (list) => {
        try {
            localStorage.setItem(PRESETS_KEY, JSON.stringify(list));
        } catch {
            /* private mode */
        }
    },
    { deep: true },
);

const presetsOpen = ref(false);
const presetQuery = ref('');
const presetSearchEl = ref<HTMLInputElement | null>(null);
/** The row being renamed, and the name being typed into it. */
const renamingPreset = ref<string | null>(null);
const renameDraft = ref('');
/** The row whose ✕ has been pressed once; a second press deletes it. */
const confirmingDelete = ref<string | null>(null);

/** This workspace's presets, resolved against the project list the sheet is showing. */
const presetList = computed(() => presetRows(presetsFor(presets.value, auth.workspace), sheet.value?.projects ?? [], today.value));
const visiblePresets = computed(() => filterPresets(presetList.value, presetQuery.value));

/**
 * The row Return starts. The "show presets" hotkey lands in the search, so a
 * saved timer is hotkey, a few letters, Return (board #569): the highlight
 * sits on the best match that can be started, the arrows walk it, and it goes
 * back to the best match whenever the search changes.
 */
const presetActive = ref(-1);
watch([presetQuery, presetsOpen], () => (presetActive.value = firstStartable(visiblePresets.value)));
// a row renamed or deleted under the highlight: keep it on a row that exists
watch(
    () => visiblePresets.value.length,
    (count) => {
        if (presetActive.value >= count) presetActive.value = firstStartable(visiblePresets.value);
    },
);
const onPresetSearchKey = (e: KeyboardEvent) => {
    const action = listKey(e);
    if (action === 'next' || action === 'prev') {
        e.preventDefault();
        presetActive.value = step(presetActive.value, action === 'next' ? 1 : -1, visiblePresets.value.length);
        nextTick(() => document.querySelector('.preset-row.active')?.scrollIntoView({ block: 'nearest' }));
    } else if (action === 'pick') {
        e.preventDefault();
        const row = visiblePresets.value[presetActive.value];
        if (row) startFromPreset(row);
    }
    // Escape is the window's (it closes the list), and Tab walks on to the rows' own buttons
};

const openPresets = () => {
    // a locked week has nothing to start, the same reason ＋ is not offered
    if (view.value !== 'main' || sheet.value?.week_locked) return;
    presetQuery.value = '';
    renamingPreset.value = null;
    confirmingDelete.value = null;
    presetsOpen.value = true;
    nextTick(() => presetSearchEl.value?.focus());
};

const closePresets = () => {
    presetsOpen.value = false;
    renamingPreset.value = null;
    confirmingDelete.value = null;
};

const togglePresets = () => (presetsOpen.value ? closePresets() : openPresets());

/** One press: the list goes away and the timer is running. */
const startFromPreset = (row: PresetRow) => {
    if (row.missing || row.blocked) return;
    closePresets();
    act(() => showEntry(api.startTimer({ project_id: row.preset.project_id, task_id: row.preset.task_id || null })));
};

const beginRename = (row: PresetRow) => {
    confirmingDelete.value = null;
    renamingPreset.value = row.preset.id;
    renameDraft.value = row.preset.name;
    nextTick(() => document.querySelector<HTMLInputElement>('.preset-rename')?.select());
};

/** Enter, the ✓, or the field losing focus — all the same thing. An empty name is refused by renamePreset. */
const commitRename = () => {
    const id = renamingPreset.value;
    renamingPreset.value = null;
    if (id) presets.value = renamePreset(presets.value, id, renameDraft.value);
};

/** Two presses, because there is no undo: the first arms the row, the second removes it. */
const deletePreset = (row: PresetRow) => {
    if (confirmingDelete.value !== row.preset.id) {
        confirmingDelete.value = row.preset.id;
        return;
    }
    confirmingDelete.value = null;
    presets.value = removePreset(presets.value, row.preset.id);
};

/** The starting point the new-entry sheet describes right now, or null until it has a project. */
const formPreset = computed(() =>
    form.value.project_id
        ? {
              name: defaultPresetName(formProject.value, form.value.task_id),
              project_id: form.value.project_id,
              task_id: form.value.task_id,
              workspace: auth.workspace,
          }
        : null,
);
/** Already in the list — so the control says so rather than offering a duplicate. */
const formPresetSaved = computed(() => !!formPreset.value && hasPreset(presets.value, formPreset.value));

const savePresetFromForm = () => {
    const draft = formPreset.value;
    if (draft) presets.value = savePreset(presets.value, draft);
};

// ---- keyboard shortcuts ----------------------------------------------------
//
// System-wide hotkeys for start/stop, a new timer, the popover, insights and
// the presets list. Rust owns the registration (it is the side that can act
// while another app has focus, and several of the actions are its own
// windows); this side owns the bindings — recording them, storing them with
// the other preferences, and handing each one over through `set_shortcut`,
// which is also what replays them at launch. See src/shortcuts.ts for the
// accelerator strings on the wire.
//
// The two that open something in this window (a new timer, the presets list)
// arrive as events Rust emits after it has shown the popover, so a hotkey and
// the ＋ / ☆ buttons end in the same call.

const { recording, shortcutTaken, applyShortcut, setShortcut, startRecording } = useShortcutRows(prefs);

/** Whether this desktop lets an app have system-wide hotkeys; where it does not, the commands to bind instead. */
const shortcutSupport = ref<{ supported: boolean; command: string }>({ supported: true, command: '' });

/** The hotkey someone gave an action, as text; '' while it has none that works. */
const ownKeys = (action: ShortcutAction): string => (shortcutSupport.value.supported && !shortcutTaken.value[action] ? shortcutText(prefs.value.shortcuts[action]) : '');
/** What the New timer button says to press: their own hotkey, else the window's ⌘N, which works either way. */
const newTimerKeys = computed(() => (ownKeys('newTimer') ? [ownKeys('newTimer')] : newEntryShortcutKeys(appleKeys, t('form.ctrlKey'))));
const presetsTitle = computed(() => (ownKeys('showPresets') ? `${t('footer.presets')} (${ownKeys('showPresets')})` : t('footer.presets')));

let refusedUnlisten: UnlistenFn | null = null;
onMounted(() => {
    listen<ShortcutAction[]>('shortcuts-refused', (e) => {
        // a key that does nothing should not be shown as set, nor asked about again at every launch
        const cleared = Object.fromEntries(e.payload.map((action) => [action, '']));
        for (const action of e.payload) invoke('set_shortcut', { action, accelerator: null }).catch(() => {});
        prefs.value.shortcuts = { ...prefs.value.shortcuts, ...cleared };
    })
        .then((off) => (refusedUnlisten = off))
        .catch(() => {});
});
onUnmounted(() => refusedUnlisten?.());

// The names of the actions in the app's language: the menu bar item's menu,
// and the dialog in which a Wayland desktop asks about a hotkey.
const sendLabels = () => {
    const labels = Object.fromEntries(SHORTCUT_ACTIONS.map((action) => [action, t(shortcutLabels[action])]));
    // the tray menu names what a click will do, so it takes both halves of a toggle
    const menu = {
        showPopover: t('settings.menuShowZebu'),
        hidePopover: t('settings.menuHideZebu'),
        showInsights: t('settings.menuShowInsights'),
        hideInsights: t('settings.menuHideInsights'),
        startTimer: t('settings.menuStartTimer'),
        stopTimer: t('settings.menuStopTimer'),
    };
    return invoke('set_labels', { labels: { ...labels, ...menu, dashboard: t('settings.openDashboard'), settings: t('footer.settings'), quit: t('settings.quit') } }).catch(() => {});
};
watch(intlLocale, sendLabels);

// ---- the first-run card ----------------------------------------------------
//
// The first time the popover opens, one card offers the three hotkeys
// that are the timer itself (src/shortcuts.ts has the keys and why). It is the
// whole onboarding: the rows are the Settings tab's own recorders, so the card
// teaches the keys and is also where they are changed; "Turn on" binds them
// and × leaves every row empty. Either answer is final — the card never comes
// back, and Settings › Keyboard shortcuts is where the rows live from then on.
//
// Nothing is registered until "Turn on": the card edits a draft. A combination
// the system refuses says so on its row and the card stays, so the person can
// record another or empty the row rather than end up with a key that is not
// there.

const offer = ref<ShortcutOffer | null>(null);
/** The update prompt waits for an idle question too. */
const updatePromptShown = computed(() => updatePromptOpen.value && !listHeld.value);
/** The card waits its turn behind anything else that has the window: a sheet, the update prompt, an idle question. */
const offerShown = computed(() => !!offer.value && !formOpen.value && !releaseLogOpen.value && !updatePromptOpen.value && !listHeld.value);
// both need the room an empty day gives up (`compact` in fitPopover)
watch([presetsOpen, offerShown], fitPopover, { flush: 'post' });
/** Whether "Turn on" has anything to bind. */
const offerHasWork = computed(() => !!offer.value && offer.value.actions.some((action) => offer.value?.draft[action]));

const answerOffer = () => {
    // a row refused on the card and then left: Settings should not open on its complaint
    const cleared = Object.fromEntries((offer.value?.actions ?? []).filter((action) => prefs.value.shortcuts[action] === '').map((action) => [action, false]));
    shortcutTaken.value = { ...shortcutTaken.value, ...cleared };
    offer.value = null;
    recording.value = null;
    prefs.value.shortcutDefaults = shortcutDefaultsVersion(appleKeys);
};

/** Put the card up if this install has not answered it and there is something on it. */
const considerOffer = () => {
    if (view.value !== 'main' || offer.value || prefs.value.shortcutDefaults >= shortcutDefaultsVersion(appleKeys)) return;
    if (!shortcutSupport.value.supported) return;
    const next = shortcutOffer(prefs.value.shortcuts, defaultShortcuts(appleKeys));
    // nothing to offer here (every row already bound): that is an answer too
    if (!next) prefs.value.shortcutDefaults = shortcutDefaultsVersion(appleKeys);
    offer.value = next;
};

const setOfferRow = (action: ShortcutAction, accel: string) => {
    if (!offer.value) return;
    offer.value = { ...offer.value, draft: assignShortcut(offer.value.draft, action, accel) };
    shortcutTaken.value = { ...shortcutTaken.value, [action]: false };
};

const turnOnOffer = async () => {
    const card = offer.value;
    if (!card) return;
    recording.value = null;
    for (const [action, accel] of offerChanges(prefs.value.shortcuts, card.draft)) await setShortcut(action, accel);
    // a refused row keeps the card up, with the reason on the row
    if (card.actions.some((action) => shortcutTaken.value[action])) return;
    answerOffer();
};

watch(view, considerOffer);

onMounted(async () => {
    // The system forgets our registrations when the app quits, so every launch
    // hands the saved bindings back; one the machine has since given to
    // another app comes back refused and says so in its row.
    await sendLabels();
    shortcutSupport.value = await invoke<{ supported: boolean; command: string }>('shortcut_support').catch(() => shortcutSupport.value);
    if (!shortcutSupport.value.supported) return;
    await Promise.all(SHORTCUT_ACTIONS.filter((action) => prefs.value.shortcuts[action]).map((action) => applyShortcut(action, prefs.value.shortcuts[action])));
    considerOffer();
});

// ---- coming back to the popover -------------------------------------------
//
// The window is hidden, not closed, so this component is never torn down: an
// unfinished sheet, the presets list and a half-recorded shortcut are all
// still on screen the next time the menubar icon is clicked — which is board
// card #141. Rust says when the window goes away and when it comes back
// (there is no window event for visibility, and a blur is not a hide when
// "hide when changing focus" is off), and the interval between the two is the
// only thing that can tell a glance at another app from a real absence.
// src/popover.ts holds the rule.

let hiddenAt = 0;
let popoverUnlisten: UnlistenFn | null = null;

const sheetKind = (): SheetKind => (!formOpen.value ? 'none' : editingEntry.value ? 'edit' : 'new');

/** Back to the plain timesheet, keeping a started entry if there is one to keep. */
const clearOverlays = (stash: boolean) => {
    if (stash) stashedDraft.value = { draft: { ...form.value }, at: Date.now() };
    formOpen.value = false;
    editingEntry.value = null;
    releaseLogOpen.value = false;
    recording.value = null;
    calendarOpen.value = false;
    closePresets();
};

/** Decide what an absence of `awayMs` does to what is on screen. `Infinity` = the user was away from the machine. */
const settleAfterAbsence = (awayMs: number) => {
    const moving = !!idleToMove;
    // The sheet for idle time waits as it was: the server checks its question
    // again on saving. It is never kept as a draft, which would forget the
    // question and count the same time twice.
    if (moving && Number.isFinite(awayMs)) return;
    const plan = planReopen({ awayMs, sheet: sheetKind(), dirty: draftTouched(form.value, openedForm) });
    if (plan.clear) clearOverlays(plan.stash && !moving);
};

const askPutAway = () => {
    if (hiddenAt || !idleLater || formOpen.value || presetsOpen.value) return;
    if (idleAsk.value && askMatchesRunning(idleAsk.value, running.value)) presentIdlePrompt(idleAsk.value, true);
};

const onPopoverVisible = (visible: boolean) => {
    if (visible) void noticeReplaced();
    if (!visible) {
        hiddenAt = Date.now();
        releaseLogOpen.value = false;
        return;
    }
    const away = hiddenAt ? Date.now() - hiddenAt : 0;
    hiddenAt = 0;
    listHeld.value = !!idleAsk.value;
    settleAfterAbsence(away);
    // a question put away earlier is asked again when the timers are looked at
    // — unless it opened for something else (a shortcut, a Focus suggestion),
    // which arrives just after this event
    setTimeout(askPutAway, 250);
    // A safety net under the watcher (board #513): opening the popover after a
    // while asks about any absence still unanswered, so a return the watcher
    // missed is caught the moment the timesheet is looked at.
    if (away >= 60_000 && running.value && !idleCheck) {
        const check = askServerAboutIdle('popover').finally(() => {
            if (idleCheck === check) idleCheck = null;
        });
        idleCheck = check;
    }
};

onMounted(() => {
    listen<boolean>('popover-visible', (e) => onPopoverVisible(e.payload)).then((off) => (popoverUnlisten = off));
});
onUnmounted(() => popoverUnlisten?.());

// Escape dismisses the presets popover and the entry sheet
// (click-away is the backdrop); the insights window handles its own Escape. While a row is
// recording, every keypress belongs to the recorder instead — Escape included,
// which cancels it rather than closing the card underneath. A preset being
// renamed swallows its own Escape too, so the field is abandoned without the
// list going with it.
const onKeydown = (e: KeyboardEvent) => {
    const action = recording.value;
    if (action) {
        e.preventDefault();
        e.stopPropagation();
        if (e.key === 'Escape') {
            recording.value = null;
            return;
        }
        const accel = accelerator(e);
        if (!accel) return; // a modifier still on its own, or a combination we can't bind: keep listening
        recording.value = null;
        // only the first-run card records here, and it edits its draft
        setOfferRow(action, accel);
        return;
    }
    // ⌘, is where a Mac keeps settings and ⌘Q is the way out of any app; a
    // menu bar app has no menu bar of its own to give them (board #627)
    const command = appleKeys ? e.metaKey : e.ctrlKey;
    if (command && !e.altKey && !e.shiftKey && (e.key === ',' || e.key.toLowerCase() === 'q')) {
        e.preventDefault();
        if (e.key === ',') openSettings();
        else invoke('quit').catch(() => {});
        return;
    }
    // ⌘N / Ctrl+N does what the footer's ＋ does, from anywhere in the popover
    // (board #449); not on the connect screen, a locked week or an open sheet.
    if (isNewEntryShortcut(e, appleKeys)) {
        e.preventDefault();
        if (view.value !== 'main' || sheet.value?.week_locked || formOpen.value) return;
        if (presetsOpen.value) closePresets();
        calendarOpen.value = false;
        releaseLogOpen.value = false;
        openForm();
        return;
    }
    // Return is the first-run card's one button, as it is a dialog's default
    // button; not while a control of the card has focus, whose own key it is.
    if (e.key === 'Enter' && offerShown.value && offerHasWork.value && !(e.target instanceof HTMLButtonElement)) {
        e.preventDefault();
        turnOnOffer();
        return;
    }
    if (e.key !== 'Escape') return;
    if (releaseLogOpen.value) releaseLogOpen.value = false;
    else if (calendarOpen.value) calendarOpen.value = false;
    else if (presetsOpen.value) closePresets();
    // the sheet, even from inside its project search, which opens with it (board #532)
    else if (formOpen.value) formOpen.value = false;
    // the first-run card: Escape is its ×
    else if (offerShown.value) answerOffer();
    else return;
    e.preventDefault();
};
onMounted(() => window.addEventListener('keydown', onKeydown));
onUnmounted(() => window.removeEventListener('keydown', onKeydown));
</script>

<template>
    <!-- ======== connect ======== -->
    <div v-if="view === 'connect'" class="connect">
        <div class="connect-logo">Zebu</div>

        <template v-if="connectState !== 'waiting'">
            <label class="field">
                <span class="field-label">{{ t('connect.workspace') }}</span>
                <span class="field-row">
                    <input
                        v-model="workspaceInput"
                        type="text"
                        autocapitalize="none"
                        autocorrect="off"
                        autocomplete="off"
                        spellcheck="false"
                        placeholder="nord-studio"
                        @keyup.enter="connect"
                    />
                    <!-- the fixed part of the address; hidden once someone pastes a full one -->
                    <span v-if="!workspaceInput.includes('.')" class="field-suffix">.{{ DEFAULT_DOMAIN }}</span>
                </span>
                <span class="hint">{{ t('connect.workspaceHint') }}</span>
            </label>
            <button class="btn-primary" :disabled="connecting || !workspaceInput.trim()" @click="connect">{{ t('connect.login') }}</button>
            <!-- fixed-height status line so an error doesn't reflow the buttons -->
            <p class="error status">{{ connectError }}</p>
        </template>

        <template v-else>
            <div class="spinner"></div>
            <p class="muted">{{ t('connect.waiting') }}</p>
            <button class="link" @click="openUrl(verificationUrl)">{{ t('connect.reopen') }}</button>
            <button class="link" @click="cancelConnect">{{ t('common.cancel') }}</button>
        </template>
    </div>

    <!-- ======== main ======== -->
    <div v-else ref="mainEl" class="main">
        <header class="header">
            <span class="header-title">{{ headerLabel }}</span>
            <div class="header-actions">
                <button v-if="!isToday" :title="t('header.jumpToToday')" @click="goDate(todayStr())">{{ t('header.today') }} <Icon name="jump" :size="10" /></button>
                <button v-tip="t('calendar.title')" :aria-label="t('calendar.title')" :aria-expanded="calendarOpen" :class="{ active: calendarOpen }" @click="calendarOpen = !calendarOpen"><Icon name="calendar" :size="14" /></button>
                <!-- opens the insights panel in its own window (src-tauri: toggle_insights) -->
                <button v-tip="t('header.insights')" :aria-label="t('header.insights')" :class="{ active: insightsOpen === 'summary' }" @click="toggleInsights('summary')">
                    <svg class="icon-chart" viewBox="0 0 14 14" width="13" height="13" aria-hidden="true">
                        <rect x="1" y="7" width="3" height="6" rx="1" />
                        <rect x="5.5" y="4" width="3" height="9" rx="1" />
                        <rect x="10" y="1" width="3" height="12" rx="1" />
                    </svg>
                </button>
                <!-- where today went, in the same window -->
                <button v-tip="prefs.focusEnabled ? t('focus.tab') : t('focus.off')" :aria-label="prefs.focusEnabled ? t('focus.tab') : t('focus.off')" :class="{ active: insightsOpen === 'focus', off: !prefs.focusEnabled }" @click="toggleFocus"><Icon name="focus" :size="14" /></button>
            </div>
        </header>

        <!-- the month, hanging from its button: point at a day to read it, click to go there -->
        <div v-if="calendarOpen" class="popover-backdrop" @click="calendarOpen = false"></div>
        <div v-if="calendarOpen && sheet" ref="calendarEl" class="calendar-popout">
            <Calendar :selected="selectedDate" :today="today" :week-start="sheet.week_start" :week-entries="sheet.entries" :elapsed="elapsed" :code-of="codeOf" @pick="pickDay" @resized="fitPopover" />
        </div>

        <!-- week strip -->
        <div class="week">
            <button class="week-nav" @click="shiftWeek(-1)"><Icon name="chevronLeft" :size="11" /></button>
            <button
                v-for="day in weekDays"
                :key="day.date"
                class="day"
                :class="{ selected: day.date === selectedDate }"
                @click="goDate(day.date)"
            >
                <span class="day-letter">{{ day.letter }}</span>
                <span class="day-total">{{ formatMinutes(day.minutes) }}</span>
            </button>
            <button class="week-nav" @click="shiftWeek(1)"><Icon name="chevronRight" :size="11" /></button>
        </div>

        <!-- an earlier day's timer, offered while today is empty (see showLastTimer) -->
        <section v-if="showLastTimer && lastTimer" class="last-timer">
            <p class="last-timer-head"><span>{{ t('timer.lastActive') }}</span><span class="last-timer-day">{{ lastTimerDay }}</span></p>
            <div class="last-timer-work">
                <EntryText :project="lastTimer.project" :code="codeOf(lastTimer.project_id)" :client="lastTimer.client" :task="lastTimer.task" :notes="lastTimer.notes" :ended="cannotStart(lastTimer.project_id)" />
                <span v-if="lastTimer.minutes != null" class="last-timer-time">{{ formatMinutes(lastTimer.minutes) }}</span>
            </div>
            <div class="last-timer-actions">
                <button :disabled="cannotResumeLast" @click="resumeLastTimer">{{ t('newDay.resumeOld') }}</button>
                <button class="last-timer-main" :disabled="!!cannotStart(lastTimer.project_id)" @click="startLastTimerAgain"><Icon name="play" /> {{ t('newDay.confirm') }}</button>
            </div>
        </section>

        <!-- a timer running on a different day than the one shown: pinned
             above the list so it neither scrolls nor pushes content around -->
        <button v-if="runningElsewhere" class="running-elsewhere" @click="goDate(runningElsewhere.date)">
            <span class="re-head">
                <span class="dot-live"></span>
                <span class="running-elsewhere-text">{{ t('timer.runningSince', { date: shortDate(runningElsewhere.date) }) }}</span>
                <span class="running-elsewhere-jump"><Icon name="jump" :size="11" /></span>
            </span>
            <span class="re-divider"></span>
            <span class="re-entry">
                <span class="re-text">
                    <span v-full-text="runningElsewhere.project" class="re-project clamp2">{{ noWidow(runningElsewhere.project ?? '') }}</span>
                    <span v-full-text="[runningElsewhere.task, runningElsewhere.notes].filter(Boolean).join(' - ')" class="re-sub clamp2">{{ noWidow([runningElsewhere.task, runningElsewhere.notes].filter(Boolean).join(' - ')) || '&nbsp;' }}</span>
                </span>
                <span class="running-elsewhere-time">{{ formatMinutes(elapsed(runningElsewhere)) }}</span>
            </span>
        </button>

        <!-- entries: the window is sized around this list, see fitPopover -->
        <main ref="entriesEl" class="entries">
            <p v-if="errorMessage" class="error">{{ errorMessage }}</p>
            <p v-if="sheet?.week_locked" class="muted locked-note">{{ t('entry.weekLocked') }}</p>

            <div v-if="!dayEntries.length && !loading && !showLastTimer" class="empty" :class="{ raised: running }">
                <button class="btn-outline" @click="openForm()">{{ isToday ? t('footer.newTimer') : t('timer.addEntry') }}</button>
            </div>

            <div v-for="entry in dayEntries" :key="entry.id" class="entry" :class="{ running: entry.timer_started_at, asking: entry.timer_started_at && idleAsk?.entryId === entry.id, flash: entry.id === flashId }" :data-entry="entry.id">
                <EntryText v-bind="entryTextProps(entry)" @edit="(field) => openEdit(entry, field)" />
                <button
                    v-if="!entry.locked && !sheet?.week_locked"
                    class="entry-time editable"
                    :title="t('entry.edit')"
                    @click="openEdit(entry, 'duration')"
                >
                    {{ formatMinutes(elapsed(entry)) }}
                </button>
                <span v-else class="entry-time">{{ formatMinutes(elapsed(entry)) }}</span>
                <!-- the idle prompt hangs from this button, in its own window (src-tauri: show_idle_prompt) -->
                <button v-if="entry.timer_started_at" class="entry-btn stop" :title="t('timer.stop')" @click="stopTimer"><Icon name="stop" :size="11" /></button>
                <button
                    v-else-if="!entry.locked && !sheet?.week_locked"
                    class="entry-btn play"
                    :disabled="!!cannotStart(entry.project_id)"
                    :title="t('timer.startHint')"
                    @click="resumeEntry(entry.id, entry.project_id)"
                >
                    <Icon name="play" :size="14" />
                </button>
                <span v-if="entry.locked" class="entry-lock" :title="t('entry.invoiced')"><Icon name="lock" /></span>
                <!-- a closed week has no play buttons: hold the lock's place where other rows have one -->
                <span v-else-if="sheet?.week_locked && !entry.timer_started_at && dayEntries.some((e) => e.locked)" class="entry-lock"></span>
            </div>
        </main>

        <!-- what changed, release by release -->
        <div v-if="releaseLogOpen" class="sheet-overlay" @click.self="releaseLogOpen = false">
            <div ref="notesSheetEl" class="sheet notes-sheet" role="dialog" aria-labelledby="release-log-title">
                <p id="release-log-title" class="sheet-title">{{ t('update.whatsNew') }}</p>
                <ReleaseNotes :releases="releaseLog" :current="appVersion" />
                <div class="sheet-actions">
                    <button class="btn-primary" @click="releaseLogOpen = false">{{ t('update.close') }}</button>
                </div>
            </div>
        </div>

        <!-- a newer release is available -->
        <div v-else-if="updatePromptShown" class="sheet-overlay" @click.self="dismissUpdate">
            <div ref="notesSheetEl" class="sheet notes-sheet">
                <p class="sheet-title">{{ t('update.available', { version: updateVersion }) }}</p>
                <p class="muted">
                    {{ updateBehind === null ? t('update.running', { current: updateCurrentVersion }) : t('update.runningBehind', { current: updateCurrentVersion, count: updateBehind }, updateBehind) }}
                    {{ t('update.body') }}
                </p>
                <ReleaseNotes v-if="offeredReleases.length" :releases="offeredReleases" />
                <div class="sheet-actions">
                    <button class="btn-outline" @click="dismissUpdate">{{ t('update.later') }}</button>
                    <button class="btn-primary" @click="installUpdate">{{ t('update.install') }}</button>
                </div>
            </div>
        </div>

        <!-- first run: the three timer hotkeys, offered once (see `offer`) -->
        <div v-if="offer && offerShown" class="sheet-overlay">
            <div class="sheet shortcut-offer">
                <button class="sheet-close" :title="t('common.close')" :aria-label="t('common.close')" @click="answerOffer"><Icon name="close" :size="11" /></button>
                <p class="sheet-title">{{ t('settings.tabShortcuts') }}</p>
                <p class="muted shortcut-offer-hint">{{ t('settings.shortcutsHint') }}</p>
                <div class="shortcut-offer-rows">
                    <div v-for="action in offer.actions" :key="action" class="pref-shortcut">
                        <div class="pref-row">
                            <span class="pref-shortcut-label">{{ t(shortcutLabels[action]) }}</span>
                            <span class="shortcut-field" :class="{ words: !appleKeys }">
                                <button
                                    class="shortcut-record"
                                    :class="{ recording: recording === action, set: !!offer.draft[action] }"
                                    :title="t('settings.recordShortcut')"
                                    @click="recording === action ? (recording = null) : startRecording(action)"
                                >
                                    {{ recording === action ? t('settings.recording') : offer.draft[action] ? shortcutText(offer.draft[action]) : t('settings.recordShortcut') }}
                                </button>
                                <button class="shortcut-clear" :class="{ empty: !offer.draft[action] }" :title="t('settings.clearShortcut')" @click="setOfferRow(action, '')"><Icon name="close" :size="9" /></button>
                            </span>
                        </div>
                        <div v-if="shortcutTaken[action]" class="shortcut-taken">{{ t('settings.shortcutTaken') }}</div>
                    </div>
                </div>
                <div class="sheet-actions">
                    <button class="btn-primary" :disabled="!offerHasWork" @click="turnOnOffer">{{ t('settings.shortcutsTurnOn') }}</button>
                </div>
            </div>
        </div>

        <!-- new entry sheet -->
        <div v-if="formOpen" class="sheet-overlay" @click.self="formOpen = false">
            <div ref="entryFormEl" class="sheet entry-fields" @keydown="onSheetKeydown">
                <div class="sheet-head">
                    <p class="sheet-title">{{ editingEntry ? t('form.editTitle') : t('form.newTitle') }}</p>
                    <button class="link sheet-head-link" @click="openUrl(`${auth.workspace}/projects`)">{{ t('form.viewProjects') }}</button>
                </div>
                <!-- the popover was put away mid-entry: this is what was typed then, not a fresh sheet -->
                <p v-if="draftRestored" class="muted">{{ t('form.draftRestored') }}</p>
                <ProjectPicker
                    ref="projectPicker"
                    class="project-field"
                    v-model="form.project_id"
                    :projects="sheet?.projects ?? []"
                    :placeholder="t('form.addProject')"
                    :search-placeholder="t('form.searchProject')"
                    :empty="t('form.noProjects')"
                    :no-client="t('form.noClient')"
                    :date="formDay"
                    :create-label="t('form.newProjectLink')"
                    @create="openUrl(`${auth.workspace}/projects/create`)"
                    @picked="onProjectPicked"
                />
                <SearchSelect
                    ref="taskPicker"
                    v-model="form.task_id"
                    :options="formTasks"
                    :text="taskName"
                    :label="taskName"
                    :placeholder="t('form.addTask')"
                    :search-placeholder="t('form.addTask')"
                    :empty="t('form.noTasks')"
                    :none-label="t('form.addTask')"
                    :disabled="!formTasks.length"
                    @picked="onTaskPicked"
                    @back="projectPicker?.open()"
                />
                <!-- keep this project and task for next time; the ☆ in the footer is where it lands.
                     No Tab stop, so Tab walks the fields in order: task, date, duration, notes. -->
                <button v-if="!editingEntry" class="link preset-save" tabindex="-1" :disabled="!form.project_id || formPresetSaved" @click="savePresetFromForm">
                    <Icon :name="formPresetSaved ? 'starFilled' : 'star'" /> {{ formPresetSaved ? t('presets.saved') : t('presets.save') }}
                </button>
                <div class="sheet-row">
                    <div class="sheet-date-field">
                        <input ref="dateEl" v-model="form.date" type="date" class="sheet-date" />
                        <button v-if="form.date !== todayStr()" type="button" class="sheet-today" tabindex="-1" @click="form.date = todayStr()">{{ t('header.today') }}</button>
                    </div>
                    <span v-if="editingEntry?.timer_started_at" class="sheet-dot" :title="t('form.timerRunning')"></span>
                    <input ref="durationEl" v-model="form.duration" class="duration" :class="{ live: editingEntry?.timer_started_at }" placeholder="0:00" />
                </div>
                <textarea
                    ref="notesEl"
                    v-model="form.notes"
                    rows="2"
                    class="sheet-notes"
                    :placeholder="t('form.notes')"
                    @input="autosizeNotes"
                    @keydown="onNotesKeydown"
                ></textarea>
                <p v-if="formError" class="error sheet-error">{{ formError }}</p>
                <div class="sheet-actions">
                    <button v-if="editingEntry && !editingEntry.timer_started_at" class="link danger sheet-delete" @click="deleteFromSheet">
                        {{ t('form.delete') }}
                    </button>
                    <button class="btn-outline" @click="formOpen = false">{{ t('common.cancel') }}</button>
                    <button class="btn-primary" :disabled="!canSubmit" :aria-keyshortcuts="appleKeys ? 'Meta+Enter' : 'Control+Enter'" @click="submitForm">
                        {{ editingEntry ? t('form.save') : !form.duration && !loggingIdle ? t('form.start') : typedMinutes !== null ? t('form.logTime', { time: formatMinutes(typedMinutes) }) : t('form.log') }}<span class="kbd-keys" aria-hidden="true"><kbd v-for="key in saveKeys" :key="key" class="kbd-hint">{{ key }}</kbd></span>
                    </button>
                </div>
            </div>
        </div>

        <!-- footer -->
        <footer class="footer">
            <div class="footer-left">
                <button v-if="!sheet?.week_locked" class="new-timer" :title="`${t('footer.newEntry')} (${newTimerKeys.join(appleKeys ? '' : '+')})`" aria-keyshortcuts="Meta+N Control+N" @click="openForm()">
                    <Icon name="plus" :size="11" /> {{ t('footer.newTimer') }}<span class="kbd-keys" aria-hidden="true"><kbd v-for="key in newTimerKeys" :key="key" class="kbd-hint">{{ key }}</kbd></span>
                </button>
                <!-- saved starting points; also reachable by hotkey (src-tauri: show_presets) -->
                <button v-if="!sheet?.week_locked" :title="presetsTitle" :aria-label="t('footer.presets')" class="footer-icon" :class="{ active: presetsOpen }" @click="togglePresets"><Icon name="star" :size="15" /></button>
            </div>
            <div class="footer-right">
                <!-- an update on offer, or the one just made: a note here, never a sheet by itself, so it takes neither room nor the keyboard -->
                <button v-if="updateStatus === 'available'" class="update-note" @click="updatePromptOpen = true">{{ t('update.toVersion', { version: updateVersion }) }}</button>
                <button v-else-if="updateStatus === 'restart'" class="update-note" @click="restartToUpdate">{{ t('update.restart') }}</button>
                <span v-else-if="updateStatus === 'downloading'" class="updated-note">{{ t('update.downloading') }}{{ updateProgress !== null ? ` ${updateProgress}%` : '' }}</span>
                <span v-else-if="updateStatus === 'installing'" class="updated-note">{{ t('update.installing') }}</span>
                <span v-else-if="updatedNote" class="updated-note">
                    <span class="updated-note-text">{{ t('update.updated', { version: appVersion }) }}</span>
                    <span class="updated-note-dash">-</span>
                    <button class="update-note" @click="openReleaseLog">{{ t('update.whatsNew') }}</button>
                    <button class="updated-note-close" :title="t('update.close')" :aria-label="t('update.close')" @click="updatedNote = false"><Icon name="close" :size="9" /></button>
                </span>
                <button :title="t('footer.settings')" aria-keyshortcuts="Meta+Comma" @click="openSettings">
                    <!-- drawn: a ⚙ glyph is a different size in every font, and an emoji in some -->
                    <svg class="icon-gear" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
                        <path
                            d="M8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M3.4 12.6l1.4-1.4M11.2 4.8l1.4-1.4"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="1.8"
                            stroke-linecap="round"
                        />
                        <circle cx="8" cy="8" r="3.6" fill="none" stroke="currentColor" stroke-width="1.6" />
                    </svg>
                </button>
            </div>
        </footer>

        <!-- presets: search, start, rename, delete — anchored to the ☆ it opened from -->
        <div v-if="presetsOpen" class="popover-backdrop" @click="closePresets"></div>
        <div v-if="presetsOpen" class="presets">
            <div class="pref-group presets-title">{{ t('presets.title') }}</div>
            <input
                ref="presetSearchEl"
                v-model="presetQuery"
                type="text"
                class="preset-search"
                :placeholder="t('presets.search')"
                autocomplete="off"
                spellcheck="false"
                @keydown="onPresetSearchKey"
            />
            <div class="preset-rows">
                <div
                    v-for="(row, i) in visiblePresets"
                    :key="row.preset.id"
                    class="preset-row"
                    :class="{ missing: row.missing, blocked: row.blocked, active: i === presetActive }"
                    @mousemove="presetActive = i"
                >
                    <template v-if="renamingPreset === row.preset.id">
                        <input
                            v-model="renameDraft"
                            class="preset-rename"
                            :aria-label="t('presets.rename')"
                            spellcheck="false"
                            @keydown.enter.prevent="commitRename"
                            @keydown.esc.stop.prevent="renamingPreset = null"
                            @blur="commitRename"
                        />
                        <button class="preset-icon" :title="t('presets.done')" @mousedown.prevent="commitRename">✓</button>
                    </template>
                    <template v-else>
                        <button
                            class="preset-start"
                            :disabled="row.missing || row.blocked"
                            :title="row.missing ? t('presets.missing') : t('presets.start', { name: row.preset.name })"
                            @click="startFromPreset(row)"
                        >
                            <span class="preset-name"><Hits :text="row.preset.name" :query="presetQuery" /></span>
                            <span class="preset-sub"><template v-if="row.missing">{{ t('presets.missing') }}</template><Hits v-else :text="row.subtitle" :query="presetQuery" /></span>
                            <span v-if="endedLabel(row.project, today)" class="preset-sub">{{ endedLabel(row.project, today) }}</span>
                        </button>
                        <button v-if="confirmingDelete === row.preset.id" class="preset-confirm" @click="deletePreset(row)">
                            {{ t('presets.confirmDelete') }}
                        </button>
                        <template v-else>
                            <button class="preset-icon" :title="t('presets.rename')" @click="beginRename(row)">
                                <!-- drawn rather than a glyph: ✎ picks up an emoji face in the webview -->
                                <svg class="icon-pencil" viewBox="0 0 14 14" width="11" height="11" aria-hidden="true">
                                    <path d="M9.55 1.35a1.35 1.35 0 0 1 1.9 1.9l-.62.62-1.9-1.9.62-.62ZM8.22 2.68l1.9 1.9-5.26 5.26-2.4.5.5-2.4 5.26-5.26Z" />
                                </svg>
                            </button>
                            <button class="preset-icon danger" :title="t('presets.delete')" @click="deletePreset(row)"><Icon name="close" :size="10" /></button>
                        </template>
                    </template>
                </div>
                <p v-if="!presetList.length" class="preset-empty">{{ t('presets.none') }}</p>
                <p v-else-if="!visiblePresets.length" class="preset-empty">{{ t('presets.noMatch') }}</p>
            </div>
        </div>

    </div>
</template>

<style scoped>
/* ---- connect ---- */
.connect {
    height: 100vh;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    padding: 28px;
    text-align: center;
}
.connect .status {
    min-height: 2.6em;
    margin: 0;
}
.connect-logo {
    font-size: 20px;
    font-weight: 700;
}
.spinner {
    width: 22px;
    height: 22px;
    border: 2.5px solid var(--border);
    border-top-color: var(--accent);
    border-radius: 50%;
    animation: spin 0.9s linear infinite;
}
@keyframes spin {
    to {
        transform: rotate(360deg);
    }
}

/* ---- layout ---- */
.main {
    height: 100vh;
    display: flex;
    flex-direction: column;
    position: relative;
}
.header {
    background: linear-gradient(180deg, var(--header-from), var(--header-to));
    color: #fff;
    height: 42px; /* fixed — the Today button coming and going must not shift it */
    padding: 0 12px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex: none;
}
.header-title {
    font-weight: 600;
}
.header-actions {
    display: flex;
    gap: 6px;
}
.header-actions button {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-height: 20px;
    color: rgba(255, 255, 255, 0.9);
    padding: 2px 7px;
    border-radius: 6px;
    font-size: 12px;
}
.header-actions button:hover,
.header-actions button.active {
    background: rgba(255, 255, 255, 0.2);
}
.header-actions button.off {
    opacity: 0.45;
}

/* ---- week strip ---- */
.week {
    display: flex;
    align-items: stretch;
    background: var(--bg-raised);
    border-bottom: 0.5px solid var(--rule);
    flex: none;
}
.week-nav {
    display: flex;
    align-items: center;
    padding: 0 8px;
    color: var(--muted);
}
.week-nav:hover {
    color: var(--text);
}
.day {
    flex: 1;
    padding: 8px 0 9px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    border-bottom: 2px solid transparent;
}
.day:hover {
    background: var(--accent-soft);
}
.day-letter {
    color: var(--muted);
    font-size: 11px;
    width: 22px;
    height: 22px;
    line-height: 22px;
    border-radius: 50%;
}
.day-total {
    color: var(--muted);
    font-size: 11px;
}
.day.selected {
    border-bottom-color: var(--accent);
}
.day.selected .day-letter {
    background: var(--accent);
    color: #fff;
    font-weight: 600;
}
.day.selected .day-total {
    color: var(--accent);
    font-weight: 600;
}

/* ---- entries ---- */
/* No scroll bar: a Mac with a mouse keeps a strip free for one, and rows
   stopped short of the edge. The row cut in half at the bottom says there is
   more (fitPopover). */
.entries {
    flex: 1;
    overflow-y: auto;
    overscroll-behavior: none; /* the last row is the end: no bounce past it */
    scrollbar-width: none;
}
.entries::-webkit-scrollbar {
    display: none;
}
.empty.raised {
    padding-bottom: 28px;
}
.empty {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 14px;
}
.entry {
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 12px 14px;
    border-bottom: 0.5px solid var(--rule); /* a hairline; a whole pixel where the screen has no half */
}
.entry:last-child {
    border-bottom: 0; /* the footer's own line is under it */
}
.entry.running {
    background: var(--running);
}
/* idle time waits for an answer: amber until it has one, as in the extension */
.entry.asking {
    background: var(--warn-soft);
    box-shadow: inset 3px 0 0 var(--warn);
}
.entry.running.asking .entry-time {
    color: var(--warn-text);
}
.entry.flash {
    animation: entry-flash 2s ease-out;
}
@keyframes entry-flash {
    0%,
    30% {
        background: var(--accent-soft);
        box-shadow: inset 3px 0 0 var(--accent);
    }
}
/* running-timer-on-another-day banner (pinned between week strip and list):
   header line + divider + an entry-style row, all one green jump target */
.running-elsewhere {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    flex: none;
    text-align: left;
    padding: 8px 12px 9px;
    margin: 10px;
    border: 1px solid var(--accent);
    border-radius: 10px;
    background: var(--accent-soft);
    color: inherit;
    font-size: 12px;
    cursor: pointer;
}
.re-head {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 11px;
}
.re-divider {
    border-top: 1px solid rgba(22, 163, 74, 0.4);
    margin: 7px -12px;
}
.re-entry {
    display: flex;
    align-items: center;
    gap: 8px;
}
.re-text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
}
.re-project {
    font-weight: 600;
    font-size: 13px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
.re-sub {
    color: var(--muted);
    font-size: 11px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
.running-elsewhere .dot-live {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--accent);
    flex-shrink: 0;
    animation: pulse-dot 2s ease-in-out infinite;
}
@keyframes pulse-dot {
    0%,
    100% {
        opacity: 1;
    }
    50% {
        opacity: 0.35;
    }
}
.running-elsewhere-time {
    font-weight: 700;
    color: var(--accent);
    white-space: nowrap;
}
.running-elsewhere-text {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
.running-elsewhere-jump {
    color: var(--accent);
    font-weight: 600;
    white-space: nowrap;
}
.running-elsewhere:hover {
    background: rgba(22, 163, 74, 0.3);
}
/* The last timer, as a card: what it was and its time, with the two ways to go on attached below. */
.last-timer {
    flex: none;
    margin: 10px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg-raised);
    overflow: hidden;
}
.last-timer-head {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    padding: 8px 12px 0;
    color: var(--muted);
    font-size: 11px;
}
.last-timer-day::first-letter {
    text-transform: uppercase;
}
.last-timer-work {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 12px;
    font-size: 13px;
}
.last-timer-work .last-timer-time {
    flex: none;
    font-size: 17px;
    font-weight: 600;
}
/* buttons, each with its own edge and shadow: a strip across the foot of the
   card read as part of the card, not as something to press */
.last-timer-actions {
    display: flex;
    gap: 8px;
    padding: 0 10px 10px;
}
.last-timer-actions button {
    flex: 1;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-height: 34px;
    padding: 6px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-raised);
    box-shadow: 0 1px 1.5px rgba(0, 0, 0, 0.08);
    font-weight: 600;
}
.last-timer-actions button:hover:enabled {
    background: color-mix(in srgb, var(--accent) 8%, var(--bg-raised));
}
.last-timer-actions button:active {
    box-shadow: none;
    transform: translateY(0.5px);
}
.last-timer-actions .last-timer-main {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
}
.last-timer-actions .last-timer-main:hover:enabled {
    background: var(--header-from);
}
.last-timer-actions button:disabled {
    opacity: 0.45;
    cursor: default;
}
.last-timer-actions button:focus-visible {
    outline: 2px solid var(--text);
    outline-offset: 2px;
}
.sheet-close {
    display: flex;
    align-items: center;
    justify-content: center;
    position: absolute;
    top: 6px;
    right: 8px;
    width: 24px;
    height: 24px;
    border: none;
    background: none;
    color: var(--muted);
    font-size: 18px;
    line-height: 1;
    cursor: pointer;
    border-radius: 6px;
}
.sheet-close:hover {
    color: var(--text);
    background: var(--bg-hover, rgba(127, 127, 127, 0.15));
}
.running-elsewhere:hover .running-elsewhere-jump {
    opacity: 0.75;
}
/* even digits: times line up between rows, and a running one keeps its width */
.entry-time,
.running-elsewhere-time,
.last-timer-time {
    font-variant-numeric: tabular-nums;
}
.entry-time {
    margin-left: 14px; /* with the row's gap: clear of the longest line beside it */
    font-size: 17px; /* the project name's: the two things read first */
    line-height: 22px;
    font-weight: 600;
    /* level with the button beside it */
    position: relative;
    top: 0.5px;
}
.entry-time.editable {
    padding: 0;
    border-radius: 3px;
}
.entry-time.editable:focus-visible {
    outline: 1px solid var(--accent);
    outline-offset: 2px;
}
.entry-time.editable:hover {
    text-decoration: underline;
}
.entry.running .entry-time {
    color: var(--accent);
}
.entry-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 34px;
    height: 34px;
    border-radius: 50%;
    border: 1px solid color-mix(in srgb, var(--muted) 75%, transparent);
    color: color-mix(in srgb, var(--muted) 45%, transparent);
    flex: none;
}
.entry-btn:disabled {
    opacity: 0.45;
    cursor: default;
}
.entry-btn.play:hover:enabled {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
}
.entry-btn.stop {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
}
.entry-lock {
    display: flex;
    justify-content: center;
    flex: none;
    width: 34px; /* the buttons', so the times above and below line up */
    color: var(--muted);
}
.locked-note {
    text-align: center;
    padding: 6px;
}
.error {
    color: var(--danger);
    text-align: center;
    padding: 6px 12px;
    font-size: 12px;
}

/* ---- new entry sheet ---- */
.sheet-overlay {
    position: absolute;
    inset: 0;
    background: rgba(0, 0, 0, 0.45);
    z-index: 40;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 16px;
}
.sheet {
    background: var(--bg-raised);
    border: 1px solid var(--border);
    border-radius: 14px;
    padding: 16px;
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 10px;
    box-shadow: 0 16px 50px rgba(0, 0, 0, 0.45);
}
/* release notes scroll inside the sheet when the window is too short for them */
.notes-sheet {
    max-height: 100%;
}
.sheet-title {
    text-align: center;
    font-weight: 600;
}
/* the entry sheet's title sits left, the projects link right (board #446) */
.sheet-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 12px;
}
.sheet-head .sheet-title {
    text-align: left;
}
.sheet-head-link {
    font-size: 11px;
    white-space: nowrap;
}
.sheet-row {
    display: flex;
    gap: 8px;
}
.duration {
    width: 74px;
    text-align: center;
    flex: none;
}
.sheet-actions {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 4px;
}
.sheet-date {
    flex: 1;
    font-size: 12px;
}
/* the date, with a way back to today inside the field, before the calendar icon */
.sheet-date-field {
    position: relative;
    display: flex;
    flex: 1;
    min-width: 0;
}
.sheet-date-field .sheet-date {
    height: 52px;
    min-width: 0;
}
.sheet-today {
    position: absolute;
    top: 50%;
    right: 40px;
    transform: translateY(-50%);
    padding: 3px 9px;
    border-radius: 999px;
    background: var(--accent-soft);
    color: var(--accent);
    font-size: 11px;
    font-weight: 600;
    white-space: nowrap;
}
.sheet-today:hover {
    background: var(--accent);
    color: #fff;
}
/* Safari's engine draws no calendar icon in the field */
@supports (font: -apple-system-body) {
    .sheet-today {
        right: 10px;
    }
}
.sheet-notes {
    resize: none;
    min-height: 54px;
    max-height: 120px;
    overflow-y: auto;
    line-height: 1.4;
}
.sheet-delete {
    margin-right: auto; /* delete left, cancel/save right */
}
.duration.live {
    color: var(--accent);
    font-weight: 600;
}
.sheet-dot {
    align-self: center;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--accent);
    flex: none;
    animation: pulse-dot 2s ease-in-out infinite;
}
/* click-away closes the presets popout */
.popover-backdrop {
    position: absolute;
    inset: 0;
    z-index: 25;
}
/* ---- presets popout ---- */
/* Anchored to the ☆ it opens from, and absolute so
   neither the list nor a long project name can push the footer around. It
   spans the popover's width (minus 8px a side)
   because a row carries a client, a project and a task on one line. */
.presets {
    position: absolute;
    bottom: 42px;
    left: 8px;
    right: 8px;
    z-index: 30;
    background: var(--bg-raised);
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 7px;
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.35);
    /* the window is only as tall as the day's list (see fit_popover), so the
       rows scroll rather than the popout running off the top edge */
    max-height: calc(100vh - 50px);
}
.calendar-popout {
    position: absolute;
    top: 40px;
    right: 8px;
    z-index: 30;
    background: var(--bg-raised);
    border: 1px solid var(--border);
    border-radius: 12px;
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.35);
}
.presets-title {
    padding: 0 2px;
}
.preset-search {
    font-size: 12px;
    padding: 5px 9px;
    flex: none;
}
/* only the rows scroll: the search field stays put while filtering */
.preset-rows {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
}
.preset-row {
    display: flex;
    align-items: center;
    gap: 1px;
    border-radius: 8px;
}
/* one highlight, moved by the pointer and by the arrows alike: the row Return starts */
.preset-row.active {
    background: var(--accent-soft);
}
.preset-start {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
    text-align: left;
    padding: 6px 8px;
    border-radius: 8px;
}
.preset-start:disabled {
    cursor: default;
}
.preset-name,
.preset-sub {
    max-width: 100%;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
.preset-name {
    font-size: 12px;
    font-weight: 600;
}
.preset-sub {
    color: var(--muted);
    font-size: 10px;
}
/* the project has gone from this workspace: the row says so and starts nothing */
.preset-row.missing .preset-name {
    color: var(--muted);
}
.preset-row.missing .preset-sub {
    color: var(--danger);
}
/* the project takes no time today: greyed out, its "Ended" label still readable */
.preset-row.blocked .preset-name,
.preset-row.blocked .preset-name + .preset-sub {
    opacity: 0.45;
}
/* dim until the row is under the pointer, so a list of presets reads as names
   rather than as a column of controls */
.preset-icon {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
    border-radius: 6px;
    color: var(--muted);
    font-size: 11px;
    line-height: 1;
    opacity: 0.5;
}
.icon-pencil {
    fill: currentColor;
    display: block;
}
.preset-row:hover .preset-icon {
    opacity: 1;
}
.preset-icon:hover {
    background: var(--bg-input);
    color: var(--text);
}
.preset-icon.danger:hover {
    color: var(--danger);
    background: none;
}
/* there is no undo, so ✕ arms the row and this is the second press */
.preset-confirm {
    flex: none;
    margin-right: 2px;
    padding: 3px 7px;
    border: 1px solid var(--danger);
    border-radius: 6px;
    color: var(--danger);
    font-size: 10px;
    white-space: nowrap;
}
.preset-confirm:hover {
    background: var(--danger);
    color: #fff;
}
.preset-rename {
    flex: 1;
    min-width: 0;
    font-size: 12px;
    padding: 5px 8px;
}
.preset-empty {
    color: var(--muted);
    font-size: 11px;
    line-height: 1.4;
    text-align: center;
    padding: 14px 10px;
}
/* the entry sheet's "save this as a preset" control */
.preset-save {
    align-self: flex-start;
    font-size: 11px;
    margin-top: -2px;
}
.preset-save:disabled {
    color: var(--muted);
    cursor: default;
}

/* ---- footer ---- */
.footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 6px 10px;
    border-top: 1px solid var(--border);
    background: var(--bg-raised);
    flex: none;
}
.footer-left {
    display: flex;
    align-items: center;
    gap: 2px;
}
.footer button {
    /* a drawing alone in a line of text hangs low, by as much as the font likes */
    display: inline-flex;
    align-items: center;
    color: var(--muted);
    font-size: 15px;
    padding: 3px 8px;
    border-radius: 6px;
}
.footer button.new-timer {
    gap: 4px;
    font-size: 12px;
    line-height: 15px;
    font-weight: 500;
    padding: 3px 6px 3px 10px;
    border-radius: 999px;
    border: 1px solid var(--border);
    color: var(--text);
}
.footer button.new-timer .kbd-keys {
    margin-left: 2px;
}
.footer button.new-timer .kbd-hint {
    color: var(--muted);
}
.footer-right {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
}
.footer button.update-note {
    flex: none;
    padding: 3px 4px;
    font-size: 11px;
    line-height: 15px;
    color: var(--accent);
}
.updated-note {
    display: flex;
    align-items: center;
    min-width: 0;
    font-size: 11px;
    line-height: 15px;
    color: var(--muted);
}
.updated-note-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}
.updated-note-dash {
    flex: none;
    margin-left: 5px; /* looks the same as the link's padding on its other side */
}
.footer button.updated-note-close {
    flex: none;
    margin-left: -4px;
    padding: 3px 4px;
}
/* level with the small letters it follows, not with the capitals */
.updated-note-close .icon {
    transform: translateY(0.7px);
}
.footer button:hover,
.footer button.active {
    background: var(--accent-soft);
    color: var(--text);
}
/* ---- shared buttons ---- */
.btn-primary {
    background: var(--accent);
    color: #fff;
    border-radius: 8px;
    padding: 8px 18px;
    font-weight: 600;
    width: 100%;
}
.btn-primary:disabled {
    opacity: 0.5;
}
.sheet-actions .btn-primary,
.sheet-actions .btn-outline {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: auto;
}
/* a shortcut inside its button (board #398): a soft filled pill, no outline
   (board #501, #511), tinted from the button's own text colour */
/* one keycap per key, side by side (board #517) */
/* the button centres them, and each cap centres its own glyph: a nudge by
   eye sat differently beside every label */
.kbd-keys {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    margin-left: 6px;
}
.kbd-hint {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    box-sizing: border-box;
    min-width: 17px;
    height: 17px; /* odd, as the line is: letters sit on whole pixels, and an even box has its middle between two */
    padding: 0 4px;
    border-radius: 4px;
    background: color-mix(in srgb, currentColor 16%, transparent);
    font: inherit;
    font-size: 10px;
    font-weight: 500;
    line-height: 11px;
    white-space: nowrap;
}
.sheet-error {
    padding: 0;
}
.btn-outline {
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 8px 18px;
    color: var(--text);
}
.btn-outline:hover {
    border-color: var(--accent);
    color: var(--accent);
    background: var(--accent-soft);
}
.link {
    color: var(--accent);
    text-align: left;
    padding: 0;
}
.muted {
    color: var(--muted);
}
/* a long name takes two lines at most, then "…"; v-full-text shows the
   whole of it on hover (issue 531) */
.clamp2 {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
    white-space: normal;
    overflow-wrap: anywhere;
}
</style>
