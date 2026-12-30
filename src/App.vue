<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { getVersion } from '@tauri-apps/api/app';
import { getCurrentWindow, LogicalSize } from '@tauri-apps/api/window';
import { openUrl } from '@tauri-apps/plugin-opener';
import { computed, nextTick, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import ProjectPicker from './ProjectPicker.vue';
import Hits from './Hits.vue';
import { listKey, step, type PickedBy } from './picker';
import SearchSelect from './SearchSelect.vue';
import { vFullText } from './fullText';
import { readActive, runningOf, supersedes, type ActiveAnswer } from './active';
import { editDurationToSave, fieldAfterTask, isStartKey, newTimerPrefill, isApplePlatform, isNewEntryShortcut, isSaveShortcut, newEntryShortcutKeys, saveShortcutKeys, taskForProject } from './entryForm';
import { api, auth, CENTRAL_URL, DEFAULT_DOMAIN, DEV_WORKSPACE, elapsedMinutes, formatMinutes, formatSpan, parseDuration, resolveWorkspaceInput, session, toDateString, Unavailable, type Entry, type ProjectStats, type Summary, type Timesheet } from './api';
import { dayLabel } from './dayLabel';
import { followToday } from './today';
import { intlLocale, LOCALE_NAMES, setLocalePreference, SUPPORTED_LOCALES } from './i18n';
import { DEFAULT_EXCLUDED, parseExcludeList } from './focus';
import { loadRules, putRule, removeRule, RULES_KEY, rulesFor, sortedRules, storeRules, type FocusRule } from './focusRules';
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
import { cardFor, clientOf, relativeDay } from './lastTimer';
import {
    accelerator,
    assignShortcut,
    defaultShortcuts,
    formatAccelerator,
    noShortcuts,
    offerChanges,
    readShortcuts,
    shortcutOffer,
    SHORTCUT_ACTIONS,
    shortcutCommand,
    shortcutDefaultsVersion,
    superKeyName,
    type ShortcutAction,
    type ShortcutOffer,
    type Shortcuts,
} from './shortcuts';
import { clockSkewMs, noteServerTime, serverNow } from './clock';
import { trayEntry as describeTray } from './tray';
import { focusAccessNote, type FocusAccess } from './focusAccess';
import { checkForUpdates, dismissUpdate, installUpdate, maybeCheckForUpdates, restartToUpdate, updateBehind, updateCurrentVersion, updateProgress, updatePromptOpen, updateReleases, updateStatus, updateVersion } from './updater';
import { justUpdated, mergeReleases, releasesBetween, type Release } from './releaseLog';
import releases from './releases.json';
import ReleaseNotes from './ReleaseNotes.vue';
import EntryText from './EntryText.vue';

const { t } = useI18n();

type View = 'connect' | 'main';

const view = ref<View>(auth.token && auth.workspace ? 'main' : 'connect');

/** A Mac, where ⌘ is the command key: which keycaps are shown, and which hotkeys come bound. */
const platformName = (navigator as Navigator & { userAgentData?: { platform?: string } }).userAgentData?.platform || navigator.platform;
const appleKeys = isApplePlatform(platformName);

// ---- preferences -----------------------------------------------------------

interface Prefs {
    appearance: 'system' | 'dark' | 'light';
    dock: boolean;
    hideOnBlur: boolean;
    idleEnabled: boolean;
    idleMinutes: number;
    language: string; // 'system' or a locale code from SUPPORTED_LOCALES
    shortcuts: Shortcuts; // system-wide hotkeys, one accelerator per action ('' = unbound)
    /** Which first-run offer of hotkeys this install has answered; 0 before any (src/shortcuts.ts). */
    shortcutDefaults: number;
    /** Focus tracking (board #401): off until the user turns it on. Rust samples nothing while false. */
    focusEnabled: boolean;
    /** Apps never recorded, one per line — the password managers by default. */
    focusExclude: string;
    /** Seconds a window needs in front before it is logged (board #445). */
    focusMinSeconds: number;
}
const prefs = ref<Prefs>({
    appearance: 'system',
    dock: false,
    hideOnBlur: true,
    idleEnabled: true,
    idleMinutes: 10,
    language: 'system',
    shortcuts: noShortcuts(),
    shortcutDefaults: 0,
    focusEnabled: false,
    focusExclude: DEFAULT_EXCLUDED.join('\n'),
    focusMinSeconds: 30,
});
try {
    Object.assign(prefs.value, JSON.parse(localStorage.getItem('zebu.prefs') ?? '{}'));
} catch {
    /* fresh defaults */
}
// the assign above is shallow, so an older build's prefs (or a hand-edited
// file) could leave a row without an accelerator to render
prefs.value.shortcuts = readShortcuts(prefs.value.shortcuts);
watch(
    prefs,
    (p) => {
        try {
            localStorage.setItem('zebu.prefs', JSON.stringify(p));
        } catch {
            /* private mode */
        }
        if (p.appearance === 'system') delete document.documentElement.dataset.theme;
        else document.documentElement.dataset.theme = p.appearance;
        setLocalePreference(p.language);
        invoke('set_dock_visible', { visible: p.dock }).catch(() => {});
        invoke('set_hide_on_blur', { hide: p.hideOnBlur }).catch(() => {});
        invoke('set_focus_tracking', {
            enabled: !!p.focusEnabled,
            exclude: parseExcludeList(p.focusExclude ?? ''),
            minSeconds: Number.isFinite(p.focusMinSeconds) && p.focusMinSeconds > 0 ? Math.round(p.focusMinSeconds) : 30,
        }).catch(() => {});
    },
    { deep: true, immediate: true },
);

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
    settingsOpen.value = false;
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
// The card above the list: the running timer, or the last one. While its entry
// is in the day on show the card stands for it, and the list leaves it out.
const card = computed(() => cardFor(running.value ? running.value.id : lastTimer.value?.entry_id, dayEntries.value, !!sheet.value?.week_locked));
const cardEntry = computed(() => card.value.row);
const listEntries = computed(() => dayEntries.value.filter((e) => e.id !== cardEntry.value?.id));
// a timer running on another day has its own banner
const runningCard = computed(() => !!running.value && !!cardEntry.value);
const showLastTimer = computed(() => !running.value && !!lastTimer.value && card.value.card);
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

// "Last running timer", and from which day when that is not today.
/** Today's timer offers Resume and Start new; an earlier day's, Resume old timer and Start today. */
const lastTimerIsToday = computed(() => {
    void now.value; // re-checked on each tick, so an open popover relabels at midnight
    return lastTimer.value?.date === todayStr();
});
const lastTimerHeading = computed(() => {
    void now.value;
    const last = lastTimer.value;
    const today = todayStr();
    return last && last.date !== today ? `${t('timer.lastActive')} · ${relativeDay(last.date, today, intlLocale.value)}` : t('timer.lastActive');
});

// Restart the old entry itself, on its own day — what Resume does for today's.
const resumeLastTimer = () => {
    const last = lastTimer.value;
    if (!last) return;
    act(() => showEntry(api.startTimer({ project_id: last.project_id, entry_id: last.entry_id, keep_date: true })));
};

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
const projectOf = (entry: Entry) => sheet.value?.projects.find((p) => p.id === entry.project_id) ?? null;

const statsFor = (entry: Entry): ProjectStats | null => {
    const stats = sheet.value?.project_stats?.[entry.project_id];
    if (!stats) return null;
    const r = running.value;
    // Stats marked live_included hold the running time already.
    if (!r || r.project_id !== entry.project_id || !runningExtra.value || stats.live_included) return stats;
    return {
        ...stats,
        total_minutes: stats.total_minutes + runningExtra.value,
        uninvoiced_minutes: stats.uninvoiced_minutes + (r.is_billable ? runningExtra.value : 0),
    };
};
/** What a row, or the card standing for it, says about an entry. */
const entryTextProps = (entry: Entry) => ({
    project: entry.project,
    code: projectOf(entry)?.code,
    client: projectOf(entry)?.client,
    task: entry.task,
    notes: entry.notes,
    waiting: waitingLabel(entry),
    waitingNow: !!entry.agent_waiting,
    stats: statsFor(entry),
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
        const button = document.querySelector<HTMLElement>('.last-timer-stop, .entry.running .entry-btn.stop');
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

const act = async (fn: () => Promise<unknown>) => {
    try {
        await fn();
        await refresh();
        updateTray();
    } catch (e: any) {
        errorMessage.value = e.message === 'unauthenticated' ? '' : e.message;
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
    if (form.value.project_id) submitForm();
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
const newEntryKeys = computed(() => newEntryShortcutKeys(appleKeys, t('form.ctrlKey')));
const onSheetKeydown = (e: KeyboardEvent) => {
    if (!isSaveShortcut(e, appleKeys)) return;
    e.preventDefault();
    if (form.value.project_id) submitForm();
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
    openedForm = { ...newTimerPrefill(sheet.value?.projects ?? [], lastTimer.value), notes: '', duration: '', date: selectedDate.value, ...prefill };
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

// focus: 'duration' when the row's time was clicked — the cursor lands in
// the time field, ready to retype it (board #520)
const openEdit = (entry: Entry, focus?: 'duration') => {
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
        if (focus === 'duration') durationEl.value?.select();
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
    return act(() => saveForm().finally(() => (submitting = false)));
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

const settingsOpen = ref(false);

// The settings popout is two tabs over one panel (board card #145): the
// preferences it has always held, and the five shortcut recorders that were
// added underneath them. Everything else in the popout — who is signed in, the
// links, the build line — is chrome for the whole thing and sits outside both.
const SETTINGS_TABS = ['preferences', 'shortcuts', 'focus'] as const;
type SettingsTab = (typeof SETTINGS_TABS)[number];
const SETTINGS_TAB_LABELS: Record<SettingsTab, string> = {
    preferences: 'settings.tabSettings',
    shortcuts: 'settings.tabShortcuts',
    focus: 'focus.tab',
};
/**
 * The tab on show. It is reset every time the popout opens rather than
 * remembered: the gear is labelled "Settings", so that is what it should
 * open on, and the window's height follows the tab — a remembered one would
 * have the popover open at a height decided by something the user did days
 * ago.
 */
const settingsTab = ref<SettingsTab>('preferences');

// Arrow keys move between tabs and take focus with them (WAI-ARIA's tabs
// pattern); a tab switches as it is selected, which is free here because both
// panels are already built. While a row is recording, every key belongs to the
// recorder instead — see `onKeydown`.
const onSettingsTabKeydown = (e: KeyboardEvent) => {
    if (recording.value) return;
    const at = SETTINGS_TABS.indexOf(settingsTab.value);
    const last = SETTINGS_TABS.length - 1;
    let next: number;
    if (e.key === 'ArrowRight') next = at === last ? 0 : at + 1;
    else if (e.key === 'ArrowLeft') next = at === 0 ? last : at - 1;
    else if (e.key === 'Home') next = 0;
    else if (e.key === 'End') next = last;
    else return;
    e.preventDefault();
    settingsTab.value = SETTINGS_TABS[next];
    (((e.currentTarget as HTMLElement).children[next] as HTMLElement | undefined) ?? null)?.focus();
};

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

/**
 * The height the window would need for the settings popout to be read without
 * scrolling, or 0 when it is closed (board card #145). The popout is anchored
 * 42px above the window's foot and keeps 8px above itself, and its border is
 * outside the scrollHeight — hence the 52.
 *
 * This is a measurement, not a constant, so splitting the popout into tabs
 * lowered it by itself: what is asked for is the tab on show, not the two
 * stacked. `settingsTab` is watched alongside `settingsOpen` so switching tabs
 * re-measures.
 *
 * Only the settings popout asks for this. The presets list is a list: it is
 * meant to scroll past a few rows, and resizing the window on every keystroke
 * in its search box would be worse than the scrollbar.
 */
const POPOUT_MARGIN = 52;
/** The "What's new" sheet, and the "Updated to X" line that leads to it (see "what's new" below). */
const releaseLogOpen = ref(false);
const updatedNote = ref(false);
/** Whichever sheet is showing release notes: that one, or the update prompt. */
const notesSheetEl = ref<HTMLElement | null>(null);
const settingsFloor = (): number => {
    const popout = mainEl.value?.querySelector<HTMLElement>('.settings');
    return popout ? popout.scrollHeight + POPOUT_MARGIN : 0;
};

/**
 * Measure what is on screen and let Rust size the window: the chrome around
 * the list (header, week strip, banners, footer — whatever is there right now),
 * the average entry row, how many rows the day has, what else sits in the
 * list, and the floor an open popout sets. Rust owns the 3.5–5.5 row clamp and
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
    // rows, the padding below them (the empty-day placeholder fills whatever
    // height the list gets, so it does not count)
    const extra =
        Array.from(list.children)
            .filter((el) => !el.classList.contains('entry') && !el.classList.contains('empty'))
            .reduce((sum, el) => sum + outerHeight(el), 0) + parseFloat(getComputedStyle(list).paddingBottom);
    const floor = Math.max(settingsFloor(), formOpen.value && entryFormEl.value ? entryFormEl.value.scrollHeight + 34 : 0, notesSheetEl.value ? notesSheetEl.value.scrollHeight + 34 : 0);
    const key = [chrome, rowHeight, rows.length, extra, floor].map((n) => Math.round(n * 10)).join('|');
    if (key === lastFit) return; // nothing that affects the height has changed
    lastFit = key;
    invoke('fit_popover', { chrome, row: rowHeight, entries: rows.length, extra, floor }).catch(() => {});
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
// `settingsOpen` is in there because that popout sets a floor under the
// window's height while it is up, and gives it back on the way out;
// `settingsTab` because its two tabs are not the same height.
watch([sheet, lastTimer, showLastTimer, errorMessage, loading, intlLocale, settingsOpen, settingsTab, releaseLogOpen, updatedNote, updatePromptOpen, listHeld, formOpen, formError, draftRestored, () => form.value.notes], fitPopover, { flush: 'post' });

// who's signed in + which build — shown in the settings popout
const me = ref<{ name: string; email: string; broadcast?: unknown } | null>(null);
const appVersion = ref('');

// ---- what's new ------------------------------------------------------------
//
// The release notes (src/releaseLog.ts) open from the settings, beside the
// update check, and from a line above the day after an update. That line is not
// a sheet on purpose: the popover may have been opened to type a new timer, and
// news must not take the keyboard from it.

const SEEN_VERSION_KEY = 'zebu.seenVersion';
const releaseLog = computed<Release[]>(() => mergeReleases(updateReleases.value, releases));
/** What the update on offer would bring; empty when the manifest has no notes. */
const offeredReleases = computed(() => releasesBetween(releaseLog.value, updateCurrentVersion.value, updateVersion.value));

const openReleaseLog = () => {
    updatedNote.value = false;
    settingsOpen.value = false;
    releaseLogOpen.value = true;
};

watch(appVersion, (version) => {
    if (!version) return;
    try {
        updatedNote.value = justUpdated(localStorage.getItem(SEEN_VERSION_KEY), version, !!localStorage.getItem('zebu.token'));
        localStorage.setItem(SEEN_VERSION_KEY, version);
    } catch {
        /* private mode: nothing to compare with */
    }
});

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
getVersion()
    .then((v) => (appVersion.value = v))
    .catch(() => {});

// ---- insights --------------------------------------------------------------
//
// The stats, the uninvoiced breakdown and the charts have their own window
// (src/Insights.vue, opened by Rust) — this popover is 380x330 and had to
// scroll them inside an overlay. Only the header button's pressed state lives
// here; Rust says when the panel goes away by itself (focus left the app, the
// menubar icon was clicked), so the button never lies about it.

const insightsOpen = ref(false);
let insightsUnlisten: UnlistenFn | null = null;

const toggleInsights = async () => {
    settingsOpen.value = false;
    closePresets();
    insightsOpen.value = await invoke<boolean>('toggle_insights').catch(() => false);
};

const closeInsights = () => {
    insightsOpen.value = false;
    invoke('close_insights').catch(() => {});
};

onMounted(() => {
    listen<boolean>('insights-visible', (e) => (insightsOpen.value = e.payload)).then((off) => (insightsUnlisten = off));
});
onUnmounted(() => insightsUnlisten?.());

// ---- focus tracking --------------------------------------------------------
//
// Board card #401. Rust records which app and window were in front into a
// local file (src-tauri/src/focus.rs); the Focus tab in Insights shows the day
// and suggests entries. This window owns only the opt-in, the exclude list,
// the delete button — and the new-entry sheet a suggestion opens, prefilled
// but not saved.

/** What the system still wants before it says which window is in front (src/focusAccess.ts). */
const focusAccess = ref<FocusAccess>('ok');
const focusSupported = computed(() => focusAccess.value !== 'unsupported');
const focusAsk = computed(() => (prefs.value.focusEnabled ? focusAccessNote(focusAccess.value) : null));
/** "Delete focus history" asks once more before it deletes. */
const focusDelete = ref<'idle' | 'confirm' | 'done'>('idle');

const checkFocusPermission = async () => {
    focusAccess.value = await invoke<FocusAccess>('focus_access').catch(() => 'ok' as const);
};
const requestFocusTitles = () => {
    invoke('focus_request_titles').catch(() => {});
    // the answer arrives in System Settings (macOS) or a moment later (GNOME), not here: look again
    setTimeout(checkFocusPermission, 1000);
    setTimeout(checkFocusPermission, 4000);
};
const deleteFocusHistory = () => {
    if (focusDelete.value !== 'confirm') {
        focusDelete.value = 'confirm';
        return;
    }
    invoke('focus_clear').catch(() => {});
    focusDelete.value = 'done';
};
watch(settingsTab, (tab) => {
    focusDelete.value = 'idle';
    if (tab === 'focus') {
        checkFocusPermission();
        focusRules.value = loadRules();
    }
});

// Rules the Focus tab's project pickers made ("acme/website · GitHub is
// Website redesign", board #512): listed here to change or drop. The Insights
// window writes them; both windows share localStorage, and each reads the key
// again when the other has written it.
const focusRules = ref<FocusRule[]>(loadRules());
const focusRuleRows = computed(() => sortedRules(rulesFor(focusRules.value, auth.workspace)));
const saveFocusRules = (next: FocusRule[]) => {
    focusRules.value = next;
    storeRules(next);
};
const changeFocusRule = (rule: FocusRule, projectId: string) => {
    if (projectId) saveFocusRules(putRule(loadRules(), { ...rule, project_id: projectId }));
};
const dropFocusRule = (rule: FocusRule) => saveFocusRules(removeRule(loadRules(), rule));
const onFocusRulesStored = (e: StorageEvent) => {
    if (e.key === null || e.key === RULES_KEY) focusRules.value = loadRules();
};
// the list is part of the settings floor, so a rule added or dropped re-measures
watch(focusRules, fitPopover, { flush: 'post' });
onMounted(() => window.addEventListener('storage', onFocusRulesStored));
onUnmounted(() => window.removeEventListener('storage', onFocusRulesStored));

let focusLogUnlisten: UnlistenFn | null = null;
let focusSettingsUnlisten: UnlistenFn | null = null;
let focusLoggedUnlisten: UnlistenFn | null = null;
// "Click here to edit" under an empty Focus tab: open the popout on Focus.
// The settingsOpen watcher lands every opening on Settings, so the tab is
// switched after it has run.
const openFocusSettings = async () => {
    settingsOpen.value = true;
    await nextTick();
    settingsTab.value = 'focus';
};
/** A suggestion from the Focus tab: the sheet opens filled in, and nothing is saved until Log. */
const openFocusSuggestion = (d: { project_id: string; task_id: string | null; minutes: number; notes: string }) => {
    if (view.value !== 'main' || sheet.value?.week_locked) return;
    settingsOpen.value = false;
    closePresets();
    const draft: EntryDraft = { project_id: d.project_id, task_id: d.task_id ?? '', notes: d.notes, duration: formatMinutes(d.minutes), date: toDateString(new Date()) };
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
onMounted(() => {
    listen('open-focus-settings', () => openFocusSettings()).then((off) => (focusSettingsUnlisten = off));
});
onUnmounted(() => {
    focusLogUnlisten?.();
    focusSettingsUnlisten?.();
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
const presetList = computed(() => presetRows(presetsFor(presets.value, auth.workspace), sheet.value?.projects ?? []));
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
    // both popouts hang off the footer and share one backdrop, so only one is
    // ever up: a click on ☆ with the settings open never gets past the
    // backdrop, but the hotkey does
    settingsOpen.value = false;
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
    if (row.missing) return;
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

/** The row being recorded right now, if any. */
const recording = ref<ShortcutAction | null>(null);
/** Rows whose combination the system refused, so the row can say so. */
const shortcutTaken = ref<Partial<Record<ShortcutAction, boolean>>>({});

const shortcutLabels: Record<ShortcutAction, string> = {
    toggleTimer: 'settings.shortcutToggleTimer',
    newTimer: 'settings.shortcutNewTimer',
    togglePopover: 'settings.shortcutTogglePopover',
    toggleInsights: 'settings.shortcutToggleInsights',
    showPresets: 'settings.shortcutShowPresets',
};

/** Whether this desktop lets an app have system-wide hotkeys; where it does not, the commands to bind instead. */
const shortcutSupport = ref<{ supported: boolean; command: string }>({ supported: true, command: '' });

/** Rows the desktop said no to after the fact (Wayland asks the person, in a dialog of its own). */
const shortcutRefused = ref<Partial<Record<ShortcutAction, boolean>>>({});
let refusedUnlisten: UnlistenFn | null = null;
onMounted(() => {
    listen<ShortcutAction[]>('shortcuts-refused', (e) => {
        // a key that does nothing should not be shown as set, nor asked about again at every launch
        const cleared = Object.fromEntries(e.payload.map((action) => [action, '']));
        for (const action of e.payload) invoke('set_shortcut', { action, accelerator: null }).catch(() => {});
        prefs.value.shortcuts = { ...prefs.value.shortcuts, ...cleared };
        shortcutRefused.value = Object.fromEntries(e.payload.map((action) => [action, true]));
    })
        .then((off) => (refusedUnlisten = off))
        .catch(() => {});
});
onUnmounted(() => refusedUnlisten?.());

// The names of the actions in the app's language: the Linux tray menu, and the
// dialog in which a Wayland desktop asks about a hotkey.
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
    return invoke('set_labels', { labels: { ...labels, ...menu, quit: t('settings.quit') } }).catch(() => {});
};
watch(intlLocale, sendLabels);

/** Hand one binding (or '' to unbind) to Rust. False when it was refused. */
const applyShortcut = async (action: ShortcutAction, accel: string): Promise<boolean> => {
    let ok = false;
    try {
        await invoke('set_shortcut', { action, accelerator: accel || null });
        ok = true;
    } catch {
        /* the system refused the combination — or there is no Tauri to ask (plain-browser dev) */
    }
    shortcutTaken.value = { ...shortcutTaken.value, [action]: !ok };
    shortcutRefused.value = { ...shortcutRefused.value, [action]: false };
    return ok;
};

/**
 * Bind what was just recorded. A combination can only mean one thing, so the
 * row that held it gives it up first — both because that is the rule and
 * because the system would otherwise refuse the new binding as taken.
 */
const setShortcut = async (action: ShortcutAction, accel: string) => {
    const next = assignShortcut(prefs.value.shortcuts, action, accel);
    const displaced = SHORTCUT_ACTIONS.filter((a) => a !== action && prefs.value.shortcuts[a] && !next[a]);
    for (const a of displaced) await applyShortcut(a, '');
    if (await applyShortcut(action, accel)) {
        prefs.value.shortcuts = next;
        return;
    }
    // refused: leave every row exactly as it was, including the displaced one
    for (const a of displaced) await applyShortcut(a, prefs.value.shortcuts[a]);
};

const clearShortcut = async (action: ShortcutAction) => {
    await applyShortcut(action, '');
    prefs.value.shortcuts = { ...prefs.value.shortcuts, [action]: '' };
    shortcutTaken.value = { ...shortcutTaken.value, [action]: false };
};

const startRecording = (action: ShortcutAction) => {
    recording.value = action;
    shortcutTaken.value = { ...shortcutTaken.value, [action]: false };
};

// Closing the popover (Escape, the backdrop, the insights button) abandons a
// recording rather than leaving it swallowing every keypress — and so does
// leaving the tab the recorder is on. Opening the popout always lands on
// Settings (see `settingsTab`).
watch(settingsOpen, (open) => {
    recording.value = null;
    if (open) settingsTab.value = 'preferences';
});
watch(settingsTab, () => (recording.value = null));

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
/** The update prompt waits for an idle question too, unless it was asked for in the settings. */
const updatePromptShown = computed(() => updatePromptOpen.value && (!listHeld.value || settingsOpen.value));
/** The card waits its turn behind anything else that has the window: a sheet, the update prompt, an idle question. */
const offerShown = computed(() => !!offer.value && !formOpen.value && !releaseLogOpen.value && !updatePromptOpen.value && !listHeld.value);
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
// unfinished sheet, the settings popout and a half-recorded shortcut are all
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
    settingsOpen.value = false;
    releaseLogOpen.value = false;
    recording.value = null;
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
    if (hiddenAt || !idleLater || formOpen.value || settingsOpen.value || presetsOpen.value) return;
    if (idleAsk.value && askMatchesRunning(idleAsk.value, running.value)) presentIdlePrompt(idleAsk.value, true);
};

const onPopoverVisible = (visible: boolean) => {
    if (!visible) {
        hiddenAt = Date.now();
        // the settings are a detour, not a place: the popover always comes
        // back on the day, however short the absence (board #422)
        settingsOpen.value = false;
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

// Escape dismisses the settings and presets popovers and the entry sheet
// (click-away is the backdrop); the insights window handles its own Escape. While a row is
// recording, every keypress belongs to the recorder instead — Escape included,
// which cancels it rather than closing the settings underneath. A preset being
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
        // the first-run card edits its draft; Settings binds at once
        if (offer.value) setOfferRow(action, accel);
        else setShortcut(action, accel);
        return;
    }
    // ⌘N / Ctrl+N does what the footer's ＋ does, from anywhere in the popover
    // (board #449); not on the connect screen, a locked week or an open sheet.
    if (isNewEntryShortcut(e, appleKeys)) {
        e.preventDefault();
        if (view.value !== 'main' || sheet.value?.week_locked || formOpen.value) return;
        if (presetsOpen.value) closePresets();
        settingsOpen.value = false;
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
    else if (presetsOpen.value) closePresets();
    else if (settingsOpen.value) settingsOpen.value = false;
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
                        placeholder="studio"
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
                <button v-if="!isToday" :title="t('header.jumpToToday')" @click="goDate(todayStr())">{{ t('header.today') }} ⤴︎</button>
                <!-- opens the insights panel in its own window (src-tauri: toggle_insights) -->
                <button :title="t('header.insights')" :class="{ active: insightsOpen }" @click="toggleInsights">
                    <svg class="icon-chart" viewBox="0 0 14 14" width="13" height="13" aria-hidden="true">
                        <rect x="1" y="7" width="3" height="6" rx="1" />
                        <rect x="5.5" y="4" width="3" height="9" rx="1" />
                        <rect x="10" y="1" width="3" height="12" rx="1" />
                    </svg>
                </button>
            </div>
        </header>

        <!-- week strip -->
        <div class="week">
            <button class="week-nav" @click="shiftWeek(-1)">‹</button>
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
            <button class="week-nav" @click="shiftWeek(1)">›</button>
        </div>

        <!-- the running timer, or the last one with the two ways to go on. The same card for both, so
             stopping only swaps the buttons; it stands for the entry's row, which leaves the list. -->
        <section
            v-if="runningCard || (showLastTimer && lastTimer)"
            class="last-timer"
            :class="{ 'is-running': runningCard, asking: runningCard && idleAsk?.entryId === cardEntry?.id, flash: cardEntry && cardEntry.id === flashId }"
            :data-entry="cardEntry?.id"
        >
            <p class="last-timer-head">{{ runningCard ? t('form.timerRunning') : lastTimerHeading }}</p>
            <div class="last-timer-work">
                <template v-if="cardEntry">
                    <EntryText v-bind="entryTextProps(cardEntry)" @edit="openEdit(cardEntry)" />
                    <button class="entry-time editable last-timer-time" :title="t('entry.edit')" @click="openEdit(cardEntry, 'duration')">{{ formatMinutes(elapsed(cardEntry)) }}</button>
                </template>
                <template v-else-if="lastTimer">
                    <EntryText :project="lastTimer.project" :client="lastTimer.client" :task="lastTimer.task" :notes="lastTimer.notes" />
                    <span v-if="lastTimer.minutes != null" class="last-timer-time">{{ formatMinutes(lastTimer.minutes) }}</span>
                </template>
            </div>
            <div class="last-timer-actions">
                <!-- the idle prompt hangs from this button, in its own window (src-tauri: show_idle_prompt) -->
                <button v-if="runningCard" class="last-timer-stop" @click="stopTimer">■ {{ t('timer.stop') }}</button>
                <template v-else>
                    <!-- green is the likelier one: going on with today's timer, or starting an earlier day's afresh -->
                    <button :class="{ 'last-timer-main': lastTimerIsToday }" @click="resumeLastTimer">{{ lastTimerIsToday ? `▶ ${t('timer.resume')}` : t('newDay.resumeOld') }}</button>
                    <button :class="{ 'last-timer-main': !lastTimerIsToday }" @click="startLastTimerAgain">{{ lastTimerIsToday ? t('timer.startNew') : `▶ ${t('newDay.confirm')}` }}</button>
                </template>
            </div>
        </section>

        <!-- after an update: a line, not a sheet, so it never takes the keyboard -->
        <div v-if="updatedNote" class="updated-note">
            <span>{{ t('update.updated', { version: appVersion }) }}</span>
            <button class="link" @click="openReleaseLog">{{ t('update.whatsNew') }}</button>
            <button class="updated-note-close" :title="t('update.close')" :aria-label="t('update.close')" @click="updatedNote = false">×</button>
        </div>

        <!-- a timer running on a different day than the one shown: pinned
             above the list so it neither scrolls nor pushes content around -->
        <button v-if="runningElsewhere" class="running-elsewhere" @click="goDate(runningElsewhere.date)">
            <span class="re-head">
                <span class="dot-live"></span>
                <span class="running-elsewhere-text">{{ t('timer.runningSince', { date: shortDate(runningElsewhere.date) }) }}</span>
                <span class="running-elsewhere-jump">⤴︎</span>
            </span>
            <span class="re-divider"></span>
            <span class="re-entry">
                <span class="re-text">
                    <span v-full-text="runningElsewhere.project" class="re-project clamp2">{{ runningElsewhere.project }}</span>
                    <span v-full-text="[runningElsewhere.task, runningElsewhere.notes].filter(Boolean).join(' — ')" class="re-sub clamp2">{{ [runningElsewhere.task, runningElsewhere.notes].filter(Boolean).join(' — ') || '&nbsp;' }}</span>
                </span>
                <span class="running-elsewhere-time">{{ formatMinutes(elapsed(runningElsewhere)) }}</span>
            </span>
        </button>

        <!-- entries: the window is sized around this list, see fitPopover -->
        <main ref="entriesEl" class="entries">
            <p v-if="errorMessage" class="error">{{ errorMessage }}</p>
            <p v-if="sheet?.week_locked" class="muted locked-note">{{ t('entry.weekLocked') }}</p>

            <div v-if="!listEntries.length && !loading" class="empty" :class="{ raised: running || showLastTimer }">
                <button class="btn-outline" @click="openForm()">{{ isToday ? t('footer.newTimer') : t('timer.addEntry') }}</button>
            </div>

            <div v-for="entry in listEntries" :key="entry.id" class="entry" :class="{ running: entry.timer_started_at, asking: entry.timer_started_at && idleAsk?.entryId === entry.id, flash: entry.id === flashId }" :data-entry="entry.id">
                <EntryText v-bind="entryTextProps(entry)" @edit="openEdit(entry)" />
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
                <button v-if="entry.timer_started_at" class="entry-btn stop" :title="t('timer.stop')" @click="stopTimer">■</button>
                <button
                    v-else-if="!entry.locked && !sheet?.week_locked"
                    class="entry-btn play"
                    :title="t('timer.startHint')"
                    @click="resumeEntry(entry.id, entry.project_id)"
                >
                    ▶
                </button>
                <span v-if="entry.locked" class="entry-lock" :title="t('entry.invoiced')">🔒</span>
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
                <button class="sheet-close" :title="t('common.close')" :aria-label="t('common.close')" @click="answerOffer">×</button>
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
                                <button class="shortcut-clear" :class="{ empty: !offer.draft[action] }" :title="t('settings.clearShortcut')" @click="setOfferRow(action, '')">✕</button>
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
                    v-model="form.project_id"
                    :projects="sheet?.projects ?? []"
                    :placeholder="t('form.addProject')"
                    :search-placeholder="t('form.searchProject')"
                    :empty="t('form.noProjects')"
                    :no-client="t('form.noClient')"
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
                    {{ formPresetSaved ? `★ ${t('presets.saved')}` : `☆ ${t('presets.save')}` }}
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
                    <button class="btn-primary" :disabled="!form.project_id" :aria-keyshortcuts="appleKeys ? 'Meta+Enter' : 'Control+Enter'" @click="submitForm">
                        {{ editingEntry ? t('form.save') : !form.duration && !loggingIdle ? t('form.start') : typedMinutes !== null ? t('form.logTime', { time: formatMinutes(typedMinutes) }) : t('form.log') }}<span class="kbd-keys" aria-hidden="true"><kbd v-for="key in saveKeys" :key="key" class="kbd-hint">{{ key }}</kbd></span>
                    </button>
                </div>
            </div>
        </div>

        <!-- footer -->
        <footer class="footer">
            <div class="footer-left">
                <button v-if="!sheet?.week_locked" class="new-timer" :title="t('footer.newEntry')" aria-keyshortcuts="Meta+N Control+N" @click="openForm()">
                    ＋ {{ t('footer.newTimer') }}<span class="kbd-keys" aria-hidden="true"><kbd v-for="key in newEntryKeys" :key="key" class="kbd-hint">{{ key }}</kbd></span>
                </button>
                <!-- saved starting points; also reachable by hotkey (src-tauri: show_presets) -->
                <button v-if="!sheet?.week_locked" :title="t('footer.presets')" :class="{ active: presetsOpen }" @click="togglePresets">☆</button>
            </div>
            <div class="footer-right">
                <button :title="t('footer.settings')" :class="{ active: settingsOpen }" @click="settingsOpen = !settingsOpen">
                    <template v-if="appleKeys">⚙</template>
                    <!-- drawn elsewhere: the font Linux falls back to has a ⚙ a third of the size -->
                    <svg v-else class="icon-gear" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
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
                    :class="{ missing: row.missing, active: i === presetActive }"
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
                            :disabled="row.missing"
                            :title="row.missing ? t('presets.missing') : t('presets.start', { name: row.preset.name })"
                            @click="startFromPreset(row)"
                        >
                            <span class="preset-name"><Hits :text="row.preset.name" :query="presetQuery" /></span>
                            <span class="preset-sub"><template v-if="row.missing">{{ t('presets.missing') }}</template><Hits v-else :text="row.subtitle" :query="presetQuery" /></span>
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
                            <button class="preset-icon danger" :title="t('presets.delete')" @click="deletePreset(row)">✕</button>
                        </template>
                    </template>
                </div>
                <p v-if="!presetList.length" class="preset-empty">{{ t('presets.none') }}</p>
                <p v-else-if="!visiblePresets.length" class="preset-empty">{{ t('presets.noMatch') }}</p>
            </div>
        </div>

        <div v-if="settingsOpen" class="popover-backdrop" @click="settingsOpen = false"></div>
        <div v-if="settingsOpen" class="settings">
            <!-- who is signed in, with the way out to the web app across from them (board #516) -->
            <div class="settings-head">
                <div v-if="me" class="settings-user">
                    <strong>{{ me.name }}</strong>
                    <span class="muted">{{ me.email }}</span>
                </div>
                <button class="link settings-dashboard" @click="openUrl(auth.workspace || CENTRAL_URL)">{{ t('settings.openDashboard') }}</button>
            </div>
            <hr class="sep" />
            <!-- Two tabs over one panel (board card #145). Only the preferences
                 are split; who is signed in, the links and the build line below
                 belong to neither tab and stay put. -->
            <div class="pref-tabs" role="tablist" :aria-label="t('footer.settings')" @keydown="onSettingsTabKeydown">
                <button
                    v-for="tab in SETTINGS_TABS"
                    :id="`settings-tab-${tab}`"
                    :key="tab"
                    class="pref-tab"
                    :class="{ selected: settingsTab === tab }"
                    type="button"
                    role="tab"
                    :aria-selected="settingsTab === tab"
                    :aria-controls="`settings-panel-${tab}`"
                    :tabindex="settingsTab === tab ? 0 : -1"
                    @click="settingsTab = tab"
                >
                    {{ t(SETTINGS_TAB_LABELS[tab]) }}
                </button>
            </div>

            <div v-if="settingsTab === 'preferences'" id="settings-panel-preferences" class="pref-panel" role="tabpanel" aria-labelledby="settings-tab-preferences">
                <label class="pref-row">
                    <span>{{ t('settings.appearance') }}</span>
                    <select v-model="prefs.appearance" class="pref-select">
                        <option value="system">{{ t('common.system') }}</option>
                        <option value="dark">{{ t('settings.dark') }}</option>
                        <option value="light">{{ t('settings.light') }}</option>
                    </select>
                </label>
                <label class="pref-row">
                    <span>{{ t('settings.language') }}</span>
                    <select v-model="prefs.language" class="pref-select">
                        <option value="system">{{ t('common.system') }}</option>
                        <option v-for="l in SUPPORTED_LOCALES" :key="l" :value="l">{{ LOCALE_NAMES[l] ?? l }}</option>
                    </select>
                </label>
                <!-- the Dock is macOS's; Windows has no taskbar button for a hidden tray popover to bring back -->
                <label v-if="appleKeys" class="pref-row">
                    <span>{{ t('settings.dock') }}</span>
                    <input v-model="prefs.dock" type="checkbox" />
                </label>
                <label class="pref-row">
                    <span>{{ t('settings.hideOnBlur') }}</span>
                    <input v-model="prefs.hideOnBlur" type="checkbox" />
                </label>
                <label class="pref-row">
                    <span class="pref-idle-label"><input v-model="prefs.idleEnabled" type="checkbox" /> {{ t('settings.idleAfter') }}</span>
                    <span class="pref-idle">
                        <input v-model.number="prefs.idleMinutes" type="number" min="1" max="120" class="pref-num" :disabled="!prefs.idleEnabled" />
                        {{ t('settings.min') }}
                    </span>
                </label>
            </div>

            <!-- focus tracking (board #401): opt-in, local only; Rust samples, the Insights window shows it -->
            <div v-else-if="settingsTab === 'focus'" id="settings-panel-focus" class="pref-panel" role="tabpanel" aria-labelledby="settings-tab-focus">
                <label class="pref-row">
                    <span>{{ t('focus.enable') }}</span>
                    <input v-model="prefs.focusEnabled" type="checkbox" :disabled="!focusSupported" />
                </label>
                <p v-if="!focusSupported" class="pref-note muted">{{ t('focus.unsupported') }}</p>
                <p v-if="focusAsk" class="pref-note focus-permission">
                    {{ t(focusAsk.text) }}
                    <button v-if="focusAsk.button" class="link" @click="requestFocusTitles">{{ t(focusAsk.button) }}</button>
                </p>
                <label class="pref-row">
                    <span>{{ t('focus.minSeconds') }}</span>
                    <span class="pref-idle">
                        <input v-model.number="prefs.focusMinSeconds" type="number" min="5" max="3600" class="pref-num" />
                        {{ t('focus.seconds') }}
                    </span>
                </label>
                <label class="pref-stack">
                    <span>{{ t('focus.exclude') }}</span>
                    <textarea v-model="prefs.focusExclude" rows="3" class="pref-exclude" spellcheck="false"></textarea>
                </label>
                <div v-if="focusRuleRows.length" class="pref-stack">
                    <span>{{ t('focus.rules') }}</span>
                    <div v-for="rule in focusRuleRows" :key="`${rule.app}\n${rule.key}`" class="focus-rule">
                        <span class="focus-rule-place" :title="rule.key ? `${rule.key} (${rule.app})` : rule.app">
                            {{ rule.key || rule.app }}<span v-if="rule.key" class="focus-rule-app">{{ rule.app }}</span>
                        </span>
                        <ProjectPicker
                            class="focus-rule-project"
                            :model-value="rule.project_id"
                            :projects="sheet?.projects ?? []"
                            :placeholder="t('form.addProject')"
                            :search-placeholder="t('form.searchProject')"
                            :empty="t('form.noProjects')"
                            :no-client="t('form.noClient')"
                            create-label=""
                            @update:model-value="changeFocusRule(rule, $event)"
                        />
                        <button class="focus-rule-remove" :title="t('focus.removeRule')" :aria-label="t('focus.removeRule')" @click="dropFocusRule(rule)">×</button>
                    </div>
                </div>
                <button class="link danger" @click="deleteFocusHistory">
                    {{ focusDelete === 'confirm' ? t('focus.deleteConfirm') : focusDelete === 'done' ? t('focus.deleted') : t('focus.delete') }}
                </button>
            </div>

            <!-- system-wide hotkeys; Rust registers them (src-tauri: set_shortcut) -->
            <div v-else id="settings-panel-shortcuts" class="pref-panel pref-shortcuts" role="tabpanel" aria-labelledby="settings-tab-shortcuts">
                <!-- what makes these different from ⌘N and ⌘↵, which only work in this window -->
                <p class="pref-note muted shortcuts-hint">{{ t(shortcutSupport.supported ? 'settings.shortcutsHint' : 'settings.shortcutsByCommand') }}</p>
                <template v-if="!shortcutSupport.supported">
                    <div v-for="action in SHORTCUT_ACTIONS" :key="action" class="pref-shortcut">
                        <span class="pref-shortcut-label">{{ t(shortcutLabels[action]) }}</span>
                        <code class="shortcut-command">{{ shortcutCommand(shortcutSupport.command, action) }}</code>
                    </div>
                </template>
                <div v-for="action in shortcutSupport.supported ? SHORTCUT_ACTIONS : []" :key="action" class="pref-shortcut">
                    <div class="pref-row">
                        <span class="pref-shortcut-label">{{ t(shortcutLabels[action]) }}</span>
                        <span class="shortcut-field" :class="{ words: !appleKeys }">
                            <button
                                class="shortcut-record"
                                :class="{ recording: recording === action, set: !!prefs.shortcuts[action] }"
                                :title="t('settings.recordShortcut')"
                                @click="recording === action ? (recording = null) : startRecording(action)"
                            >
                                {{ recording === action ? t('settings.recording') : prefs.shortcuts[action] ? shortcutText(prefs.shortcuts[action]) : t('settings.recordShortcut') }}
                            </button>
                            <!-- always rendered so clearing a binding can't shift the row -->
                            <button class="shortcut-clear" :class="{ empty: !prefs.shortcuts[action] }" :title="t('settings.clearShortcut')" @click="clearShortcut(action)">✕</button>
                        </span>
                    </div>
                    <div v-if="shortcutTaken[action]" class="shortcut-taken">{{ t('settings.shortcutTaken') }}</div>
                    <div v-else-if="shortcutRefused[action]" class="shortcut-taken">{{ t('settings.shortcutRefused') }}</div>
                </div>
            </div>

            <hr class="sep" />
            <!-- the build and the update check on the left, leaving and quitting on the right, all in the small print (board #516) -->
            <div class="build-row">
                <span class="build-left">
                    <span class="build-line">{{ appVersion ? `v${appVersion}` : '' }}<span v-if="live" class="live-dot" :title="t('settings.live')" /></span>
                    <button v-if="updateStatus === 'available'" class="link update-link" @click="installUpdate">{{ t('update.installVersion', { version: updateVersion }) }}</button>
                    <span v-else-if="updateStatus === 'checking'" class="muted update-status">{{ t('update.checking') }}</span>
                    <span v-else-if="updateStatus === 'downloading'" class="muted update-status">{{ t('update.downloading') }}{{ updateProgress !== null ? ` ${updateProgress}%` : '' }}</span>
                    <span v-else-if="updateStatus === 'installing'" class="muted update-status">{{ t('update.installing') }}</span>
                    <!-- a Linux package install: the system brings the updates -->
                    <span v-else-if="updateStatus === 'system'" class="muted update-status">{{ t('update.bySystem') }}</span>
                    <button v-else-if="updateStatus === 'restart'" class="link update-link" @click="restartToUpdate">{{ t('update.restart') }}</button>
                    <!-- a finished check is itself the button to check again -->
                    <button v-else-if="updateStatus === 'upToDate'" class="link update-link" :title="t('update.check')" @click="checkForUpdates(true)">{{ t('update.upToDate') }}</button>
                    <button v-else-if="updateStatus === 'error'" class="link update-link" :title="t('update.check')" @click="checkForUpdates(true)">{{ t('update.failed') }}</button>
                    <button v-else class="link update-link" @click="checkForUpdates(true)">{{ t('update.check') }}</button>
                    <button class="link update-link" @click="openReleaseLog">{{ t('update.whatsNew') }}</button>
                </span>
                <span class="build-right">
                    <button class="link small-link" @click="disconnect()">{{ t('settings.disconnect') }}</button>
                    <button class="link small-link" @click="invoke('quit')">{{ t('settings.quit') }}</button>
                </span>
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
    color: rgba(255, 255, 255, 0.9);
    padding: 2px 7px;
    border-radius: 6px;
    font-size: 12px;
}
.header-actions button:hover,
.header-actions button.active {
    background: rgba(255, 255, 255, 0.2);
}

/* ---- week strip ---- */
.week {
    display: flex;
    align-items: stretch;
    background: var(--bg-raised);
    border-bottom: 1px solid var(--border);
    flex: none;
}
.week-nav {
    padding: 0 8px;
    color: var(--muted);
    font-size: 15px;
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
    font-variant-numeric: tabular-nums;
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
.entries {
    flex: 1;
    overflow-y: auto;
    padding: 0 0 8px;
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
    gap: 8px;
    padding: 9px 12px;
    border-bottom: 1px solid var(--border);
}
.entry.running {
    background: var(--accent-soft);
}
/* idle time waits for an answer: amber until it has one, as in the extension */
.entry.asking {
    background: var(--warn-soft);
    box-shadow: inset 3px 0 0 var(--warn);
}
.entry.running.asking .entry-time {
    color: var(--warn-text);
    animation: none;
}
.entry.flash,
.last-timer.flash {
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
    animation: pulse-dot 1.6s ease-in-out infinite;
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
    font-variant-numeric: tabular-nums;
    color: var(--accent);
    white-space: nowrap;
    font-family: ui-monospace, Menlo, monospace;
    animation: pulse-dot 1.6s ease-in-out infinite;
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
/* The same card while its timer runs: nothing moves when it stops. */
.last-timer.is-running {
    border-color: var(--accent);
    background: var(--accent-soft);
}
.last-timer.is-running .last-timer-time {
    color: var(--accent);
}
/* idle time waiting for an answer, as on a row */
.last-timer.asking {
    border-color: var(--warn);
    background: var(--warn-soft);
}
.last-timer.asking .last-timer-time {
    color: var(--warn-text);
}
.last-timer.is-running .last-timer-actions {
    border-top-color: rgba(22, 163, 74, 0.4);
}
.last-timer.is-running .last-timer-actions button:hover {
    background: rgba(22, 163, 74, 0.3);
}
.last-timer-head {
    padding: 8px 12px 0;
    text-align: center;
    color: var(--muted);
    font-size: 11px;
}
.last-timer-work {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 4px 12px 10px;
    font-size: 13px;
}
/* the client above the project */
.last-timer-work :deep(.entry-client) {
    order: -1;
}
.last-timer-work .last-timer-time {
    flex: none;
    font-size: 15px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
}
.last-timer-actions {
    display: flex;
    border-top: 1px solid var(--border);
}
.last-timer-actions button {
    flex: 1;
    min-height: 38px;
    padding: 6px 12px;
    text-align: center;
    font-weight: 600;
}
.last-timer-actions button:hover {
    background: var(--accent-soft);
}
.last-timer-actions .last-timer-main {
    background: var(--accent);
    color: #fff;
}
.last-timer-actions .last-timer-main:hover {
    background: var(--header-from);
}
.last-timer-actions button:disabled {
    opacity: 0.6;
}
.last-timer-actions button:focus-visible {
    outline: 2px solid var(--text);
    outline-offset: -4px;
}
.sheet-close {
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
.entry-time {
    font-variant-numeric: tabular-nums;
    font-size: 14px;
    font-weight: 600;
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
    animation: pulse-dot 1.6s ease-in-out infinite;
}
.entry-btn {
    width: 26px;
    height: 26px;
    border-radius: 50%;
    border: 1px solid var(--border);
    color: var(--muted);
    font-size: 11px;
    flex: none;
}
.entry-btn.play:hover {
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
    font-size: 11px;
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
.updated-note {
    display: flex;
    align-items: baseline;
    gap: 8px;
    padding: 6px 12px;
    font-size: 11px;
    color: var(--muted);
    border-bottom: 1px solid var(--border);
}
.updated-note .link {
    font-size: 11px;
    color: var(--accent);
}
.updated-note-close {
    margin-left: auto;
    color: var(--muted);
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
    font-variant-numeric: tabular-nums;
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
    animation: pulse-dot 1.6s ease-in-out infinite;
}
.link.danger {
    color: var(--danger);
}

/* click-away closes the settings popout */
.popover-backdrop {
    position: absolute;
    inset: 0;
    z-index: 25;
}
.settings-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
}
.settings-user {
    display: flex;
    flex-direction: column;
    min-width: 0;
    padding: 2px 2px 0;
}
.settings-dashboard {
    flex: none;
    margin-left: auto;
    padding-top: 3px;
    font-size: 12px;
}
.settings-user .muted {
    font-size: 11px;
}
.sep {
    border: none;
    border-top: 1px solid var(--border);
    margin: 2px 0;
}
/* ---- settings tabs ---- */
/* The week strip's selected-day treatment, borrowed rather than reinvented:
   muted labels, an accent underline on the one showing, accent-soft on hover.
   Two equal halves of the popout's width — 173px each, which fits all ten
   locales on one line at 12px, the longest being "Scorciatoie da tastiera" and
   "キーボードショートカット". Nothing is truncated: a label longer than any of
   the ten wraps onto a second line (both tabs stretch together), because a tab
   that cannot be read is worse than a tab that is two lines tall. */
.pref-tabs {
    display: flex;
    align-items: stretch;
    border-bottom: 1px solid var(--border);
    margin: -2px -4px 0;
}
.pref-tab {
    flex: 1 1 0;
    min-width: 0;
    padding: 5px 6px 6px;
    font-size: 12px;
    line-height: 1.3;
    text-align: center;
    color: var(--muted);
    border-bottom: 2px solid transparent;
    margin-bottom: -1px;
}
.pref-tab:hover {
    background: var(--accent-soft);
    color: var(--text);
}
.pref-tab.selected {
    color: var(--accent);
    font-weight: 600;
    border-bottom-color: var(--accent);
}
.pref-tab:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
    border-radius: 6px;
}
/* the popout's own 8px gap separates the sections; inside a panel the rows are
   their own rhythm */
.pref-panel {
    display: flex;
    flex-direction: column;
    gap: 8px;
}
.pref-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 12px;
    padding: 1px 2px;
}
.pref-row .pref-select {
    width: auto;
    padding: 3px 26px 3px 8px;
    font-size: 12px;
}
.pref-idle-label {
    display: flex;
    align-items: center;
    gap: 6px;
}
.pref-idle {
    display: flex;
    align-items: center;
    gap: 4px;
    color: var(--muted);
}
.pref-num {
    width: 46px;
    padding: 3px 6px;
    text-align: center;
    font-size: 12px;
}

/* ---- focus tracking (settings) ---- */
.pref-note {
    font-size: 11px;
    line-height: 1.4;
    padding: 0 2px;
}
.focus-permission .link {
    font-size: 11px;
    margin-left: 2px;
}
.pref-stack {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    padding: 1px 2px;
}
.pref-exclude {
    font-size: 11px;
    line-height: 1.4;
    padding: 4px 8px;
    resize: none;
}
.focus-rule {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11px;
}
.focus-rule-place {
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}
.focus-rule-app {
    margin-left: 5px;
    color: var(--muted);
}
.focus-rule-project {
    flex: 0 0 48%;
    width: 48%;
}
.focus-rule-project :deep(.picker-button),
.focus-rule-project :deep(input) {
    font-size: 11px;
    padding-top: 3px;
    padding-bottom: 3px;
}
/* the row is narrow: the button names the project, the list has the rest */
.focus-rule-project :deep(.picker-button .picker-code),
.focus-rule-project :deep(.picker-button .picker-client) {
    display: none;
}
/* The popout scrolls, so a floating list would be cut at its edge: open, the
   picker takes a line of its own and its list pushes the rows below down. */
.focus-rule:has(.picker-list) {
    flex-wrap: wrap;
}
.focus-rule:has(.picker-list) .focus-rule-project {
    order: 3;
    flex-basis: 100%;
    width: 100%;
}
.focus-rule-project :deep(.picker-list) {
    position: static;
    margin-top: 4px;
    box-shadow: none;
}
.focus-rule-remove {
    flex: none;
    color: var(--muted);
    font-size: 15px;
    line-height: 1;
    padding: 0 4px;
    border-radius: 5px;
}
.focus-rule-remove:hover {
    color: var(--danger);
}

/* ---- keyboard shortcuts (settings) ---- */
/* Tighter than the other panel: these are five rows of one kind, and the 8px
   the preferences use between unlike rows only makes the list longer. The tab
   above is the heading the section used to carry inside it. */
.pref-shortcuts {
    gap: 3px;
}
.shortcuts-hint {
    margin-bottom: 4px;
}
/* The first-run card: the Settings tab's rows on a sheet of their own, with
   more air between them — three rows are the whole card, not a list to scan. */
.shortcut-offer {
    position: relative;
    padding: 18px;
}
/* title, hint and row labels share one left edge */
.shortcut-offer .sheet-title {
    text-align: left;
}
.shortcut-offer-hint {
    font-size: 12px;
    line-height: 1.4;
    margin-top: -6px;
}
.shortcut-offer-rows {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 6px 0 2px;
}
.shortcut-offer .pref-row {
    font-size: 13px;
    padding: 0;
}
.shortcut-offer .shortcut-taken {
    padding: 2px 0 0;
}
/* the presets popout's title */
.pref-group {
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--muted);
    padding: 0 2px;
}
.pref-shortcut .pref-row {
    align-items: center;
}
/* The popout now spans the window, which is enough for every locale's label on
   one line (board card #145). Wrapping is left in as the safety valve — a
   longer translation than any of the ten should still break rather than push
   the recorder off the edge — but nothing shipped reaches it. */
.pref-shortcut-label {
    min-width: 0;
    line-height: 1.3;
    overflow-wrap: anywhere;
}
/* A field of its own width, so a row does not resize as it goes from its
   placeholder to a combination — and the clear control sits inside it, which
   is also the only way both fit across 250px. */
.shortcut-field {
    position: relative;
    flex: none;
}
/* One height whatever it holds: the placeholder is 11px and a combination
   13px, and with three rows bound from the start (board #569) the list read
   as two sizes of row, and a row jumped when it was recorded or cleared. */
.shortcut-record {
    display: block;
    width: 116px;
    height: 24px;
    padding: 0 8px;
    line-height: 22px;
    font-size: 11px;
    text-align: center;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--muted);
    background: var(--bg-input);
    border: 1px solid var(--border);
    border-radius: 6px;
}
.shortcut-record:hover {
    border-color: var(--accent);
    color: var(--text);
}
/* a bound combination is the row's value, not its placeholder */
.shortcut-record.set {
    color: var(--text);
    font-size: 13px;
    letter-spacing: 0.08em;
}
.shortcut-record.recording,
.shortcut-record.recording:hover {
    border-color: var(--accent);
    color: var(--accent);
    background: var(--accent-soft);
}
/* ⌃⌥⇧P is four signs, Ctrl+Alt+Shift+P is a line of text */
.shortcut-field.words .shortcut-record {
    width: 140px;
}
.shortcut-field.words .shortcut-record.set {
    padding-right: 18px;
    font-size: 11.5px;
    letter-spacing: 0;
}
.shortcut-clear {
    position: absolute;
    right: 2px;
    top: 50%;
    transform: translateY(-50%);
    color: var(--muted);
    font-size: 10px;
    line-height: 1;
    padding: 3px;
}
.shortcut-clear:hover {
    color: var(--danger);
}
.shortcut-clear.empty {
    visibility: hidden;
    pointer-events: none;
}
.shortcut-command {
    display: block;
    margin-top: 2px;
    font-size: 11px;
    overflow-wrap: anywhere;
    user-select: all;
    -webkit-user-select: all;
}
.shortcut-taken {
    font-size: 10px;
    line-height: 1.3;
    color: var(--danger);
    padding: 1px 2px 0;
}
.icon-gear {
    display: block;
}
.icon-chart {
    fill: currentColor;
    display: block;
}
.build-row {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: 4px 12px;
    min-width: 0;
}
.build-left,
.build-right {
    display: flex;
    align-items: baseline;
    gap: 10px;
    min-width: 0;
}
.build-right {
    margin-left: auto;
}
.small-link {
    font-size: 10px;
    white-space: nowrap;
}
.small-link:hover,
.settings-dashboard:hover {
    text-decoration: underline;
}
/* pushes are arriving: the pill follows the workspace within a blink */
.live-dot {
    display: inline-block;
    width: 6px;
    height: 6px;
    margin-left: 6px;
    border-radius: 50%;
    background: var(--accent);
    vertical-align: middle;
}

.build-line,
.update-status,
.update-link {
    color: var(--muted);
    font-size: 10px;
    margin: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
.update-link {
    color: var(--accent);
    flex: none;
}

/* ---- presets popout ---- */
/* Anchored to the ☆ it opens from, and absolute like the settings popout so
   neither the list nor a long project name can push the footer around. It
   spans the popover's width (minus the same 8px the settings popout keeps)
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
    color: var(--muted);
    font-size: 15px;
    padding: 3px 8px;
    border-radius: 6px;
}
.footer button.new-timer {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 12px;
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
.footer button:hover,
.footer button.active {
    background: var(--accent-soft);
    color: var(--text);
}
/* Spans the popover's width rather than the 250px column it used to be (board
   card #145). At 250 the shortcut labels wrapped onto two lines in every
   locale, which is what made the popout tall enough to need scrolling in the
   first place; the width the window already has costs nothing and buys back
   about five lines. It cannot be wider than this — a webview cannot paint
   outside its window, and widening the window would widen the timesheet with
   it. */
.settings {
    position: absolute;
    bottom: 42px;
    left: 8px;
    right: 8px;
    z-index: 30;
    background: var(--bg-raised);
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.35);
    /* The window is only as tall as the day's list (see fit_popover), and the
       popout is anchored to the footer — so on a genuinely short day it still
       scrolls rather than running off the top edge. */
    max-height: calc(100vh - 50px);
    overflow-y: auto;
    overscroll-behavior: contain;
    /* Only ever scrolls down. With a mouse attached macOS shows classic
       scrollbars, and WebKit then offered a sideways one as well (board
       #454); the gutter keeps the width the same whether it scrolls or not. */
    overflow-x: hidden;
    scrollbar-gutter: stable;
    /* The gutter is a thin scrollbar of our own, taken off the right padding,
       so the content sits as far from the right edge as from the left (board
       #516). The system's classic scrollbar reserved 15px there on a Mac with
       a mouse attached, scrolling or not. */
    padding-right: 6px;
}
.settings::-webkit-scrollbar {
    width: 6px;
}
.settings::-webkit-scrollbar-thumb {
    background: var(--border);
    border-radius: 3px;
}
.settings::-webkit-scrollbar-track {
    background: transparent;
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
    width: auto;
}
/* a shortcut inside its button (board #398): a soft filled pill, no outline
   (board #501, #511), tinted from the button's own text colour */
/* one keycap per key, side by side (board #517) */
.kbd-keys {
    display: inline-flex;
    gap: 2px;
    margin-left: 6px;
    vertical-align: 1px;
}
.kbd-hint {
    padding: 0 5px;
    border-radius: 4px;
    background: color-mix(in srgb, currentColor 16%, transparent);
    font: inherit;
    font-size: 10px;
    font-weight: 500;
    line-height: 16px;
    vertical-align: 1px;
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
