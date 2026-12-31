<script setup lang="ts">
// The Settings window (board #627). It used to be a popout inside the timer's
// popover; a Mac keeps settings in a window of their own, opened with ⌘, and
// closed like any other. Rust builds it (`open_settings`, label `settings`).
//
// What it changes it stores: the preferences go to localStorage, where the
// popover reads them again and tells Rust (src/usePrefs.ts), and a shortcut is
// handed to Rust as it is recorded. The two things only the popover can do —
// sign out, and say whether pushes are arriving — go over an event each.
import { invoke } from '@tauri-apps/api/core';
import { emitTo, listen, type UnlistenFn } from '@tauri-apps/api/event';
import { getVersion } from '@tauri-apps/api/app';
import { getCurrentWindow, LogicalSize } from '@tauri-apps/api/window';
import { openUrl } from '@tauri-apps/plugin-opener';
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Icon from './Icon.vue';
import RulesEditor from './RulesEditor.vue';
import { api, auth, CENTRAL_URL, toDateString, type ProjectOption } from './api';
import { isApplePlatform } from './entryForm';
import { contentHeight } from './fitWindow';
import { focusAccessNote, type FocusAccess } from './focusAccess';
import { loadRules, putRules, removeRules, RULES_KEY, rulesFor, sortedRules, storeRules, type FocusRule } from './focusRules';
import { intlLocale, LOCALE_NAMES, SUPPORTED_LOCALES } from './i18n';
import { shortcutLabels, useShortcutRows } from './shortcutRows';
import { accelerator, formatAccelerator, SHORTCUT_ACTIONS, shortcutCommand, superKeyName, type ShortcutAction } from './shortcuts';
import { checkForUpdates, installUpdate, restartToUpdate, updateProgress, updateReleases, updateStatus, updateVersion } from './updater';
import { shownReleases } from './releaseLog';
import { loadSiteReleases, siteReleases } from './siteLog';
import releases from './releases.json';
import ReleaseNotes from './ReleaseNotes.vue';
import { usePrefs } from './usePrefs';

const { t } = useI18n();

const platformName = (navigator as Navigator & { userAgentData?: { platform?: string } }).userAgentData?.platform || navigator.platform;
const appleKeys = isApplePlatform(platformName);

const prefs = usePrefs();

// ---- tabs ------------------------------------------------------------------

const TABS = ['preferences', 'shortcuts', 'focus', 'account'] as const;
type Tab = (typeof TABS)[number];
const TAB_LABELS: Record<Tab, string> = {
    preferences: 'settings.tabGeneral',
    shortcuts: 'settings.tabShortcuts',
    focus: 'focus.tab',
    account: 'settings.tabAccount',
};
/** Rust names a tab after the `/` when something asked for one ("Click here to edit" under an empty Focus tab). */
const asked = location.hash.split('/')[1] as Tab | undefined;
const tab = ref<Tab>(asked && TABS.includes(asked) ? asked : 'preferences');

// Arrow keys move between tabs and take focus with them (WAI-ARIA's tabs
// pattern). While a row is recording, every key belongs to the recorder.
const onTabKeydown = (e: KeyboardEvent) => {
    if (recording.value) return;
    const at = TABS.indexOf(tab.value);
    const last = TABS.length - 1;
    let next: number;
    if (e.key === 'ArrowRight') next = at === last ? 0 : at + 1;
    else if (e.key === 'ArrowLeft') next = at === 0 ? last : at - 1;
    else if (e.key === 'Home') next = 0;
    else if (e.key === 'End') next = last;
    else return;
    e.preventDefault();
    tab.value = TABS[next];
    (((e.currentTarget as HTMLElement).children[next] as HTMLElement | undefined) ?? null)?.focus();
};

// ---- the window ------------------------------------------------------------

const WIDTH = 520; // SETTINGS_WIDTH in lib.rs
/** The rules editor is a table with a toolbar over it, and gets the room of one. */
const RULES_WIDTH = 680;

/**
 * The window is as tall as the tab on show. It is built hidden and shown by
 * the first measurement, so it never appears at the wrong height; Rust shows
 * it anyway if this never runs.
 */
let shown = false;
const fit = async () => {
    await nextTick();
    try {
        const win = getCurrentWindow();
        // never taller than the display: past that the page scrolls
        await win.setSize(new LogicalSize(rulesOpen.value ? RULES_WIDTH : WIDTH, Math.min(contentHeight(), window.screen.availHeight - 60)));
        if (shown) return;
        shown = true;
        await win.show();
        await win.setFocus();
    } catch {
        /* a plain browser: nothing to size */
    }
};

/** The rules editor, shown in place of the Focus pane the way a sheet would cover it. */
const rulesOpen = ref(false);

// As in any Mac settings window, the title is the pane on show.
const title = computed(() => (tab.value === 'focus' && rulesOpen.value ? t('focus.rules') : t(TAB_LABELS[tab.value])));
watch(
    title,
    (now) => {
        document.title = now;
        try {
            getCurrentWindow()
                .setTitle(now)
                .catch(() => {});
        } catch {
            /* not inside Tauri */
        }
    },
    { immediate: true },
);

const close = () => {
    try {
        getCurrentWindow()
            .close()
            .catch(() => {});
    } catch {
        /* not inside Tauri */
    }
};

// ---- who is signed in, which build -----------------------------------------

const me = ref<{ name: string; email: string } | null>(null);
const appVersion = ref('');
/** The release notes, opened under the build row; an update on offer brings its own (src/releaseLog.ts). */
const releaseLog = computed(() => shownReleases(siteReleases.value, updateReleases.value, releases));
const notesOpen = ref(false);
watch(notesOpen, (open) => {
    if (open) void loadSiteReleases();
});
/** Whether pushes are arriving, as the popover (which owns the socket) says. */
const live = ref(false);
const connected = computed(() => !!(auth.token && auth.workspace));

/** Signing out is the popover's: it owns the session and everything hanging off it. */
const disconnect = () => {
    emitTo('main', 'settings-disconnect').catch(() => {});
    close();
};

// ---- focus tracking --------------------------------------------------------

/** What the system still wants before it says which window is in front (src/focusAccess.ts). */
const focusAccess = ref<FocusAccess>('ok');
const focusSupported = computed(() => focusAccess.value !== 'unsupported');
const focusAsk = computed(() => (prefs.value.focusEnabled ? focusAccessNote(focusAccess.value) : null));
/**
 * The switch's label is one sentence in every locale, "what it does — where
 * it is kept": beside a switch it reads better as a title over a note, so it
 * is shown in the two halves it was written in.
 */
const focusEnable = computed(() => {
    const [title, ...rest] = t('focus.enable').split(/\s[—–]\s|:\s/);
    return { title, note: rest.join(' — ') };
});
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

// Rules the Focus tab's project pickers made ("acme/website · GitHub is
// Website redesign", board #512): listed here to change or drop. The Insights
// window writes them; the windows share localStorage, and each reads the key
// again when another has written it.
const focusRules = ref<FocusRule[]>(loadRules());
const focusRuleRows = computed(() => sortedRules(rulesFor(focusRules.value, auth.workspace)));
/** The projects a rule can point at; asked for once, when there is a rule to show. */
const projects = ref<ProjectOption[]>([]);
let projectsAsked = false;
const loadProjects = () => {
    if (projectsAsked || !connected.value || !focusRuleRows.value.length) return;
    projectsAsked = true;
    api.timesheet(toDateString(new Date()))
        .then((sheet) => (projects.value = sheet.projects))
        .catch(() => (projectsAsked = false));
};
const saveFocusRules = (next: FocusRule[]) => {
    focusRules.value = next;
    storeRules(next);
};
const assignFocusRules = (rules: FocusRule[], projectId: string) => saveFocusRules(putRules(loadRules(), rules, projectId, auth.workspace));
const dropFocusRules = (rules: FocusRule[]) => saveFocusRules(removeRules(loadRules(), rules));
// nothing left to edit: back to the pane
watch(focusRuleRows, (rows) => {
    if (!rows.length) rulesOpen.value = false;
});
const onStored = (e: StorageEvent) => {
    if (e.key === null || e.key === RULES_KEY) focusRules.value = loadRules();
};

watch(
    tab,
    (now) => {
        focusDelete.value = 'idle';
        if (now !== 'focus') return;
        checkFocusPermission();
        focusRules.value = loadRules();
        loadProjects();
    },
    { immediate: true },
);

// ---- keyboard shortcuts ----------------------------------------------------

const { recording, shortcutTaken, shortcutRefused, setShortcut, clearShortcut, startRecording } = useShortcutRows(prefs);
/** Whether this desktop lets an app have system-wide hotkeys; where it does not, the commands to bind instead. */
const shortcutSupport = ref<{ supported: boolean; command: string }>({ supported: true, command: '' });
const shortcutText = (accel: string): string => formatAccelerator(accel, appleKeys ? undefined : { ctrl: t('form.ctrlKey'), super: superKeyName(platformName) });

// leaving the tab the recorder is on abandons a recording rather than leaving it swallowing every keypress
watch(tab, () => {
    recording.value = null;
    rulesOpen.value = false;
});

// every height the window can have: the tab, what a tab grows by, the language
watch([tab, rulesOpen, focusRules, focusAsk, focusSupported, shortcutSupport, shortcutTaken, shortcutRefused, me, updateStatus, notesOpen, intlLocale], fit, { flush: 'post' });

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
        setShortcut(action, accel);
        return;
    }
    // an open search list took this Escape to close itself: it is not also the editor's, or the window's
    if (e.key === 'Escape' && e.defaultPrevented) return;
    const command = appleKeys ? e.metaKey : e.ctrlKey;
    if (command && e.key.toLowerCase() === 'q') {
        e.preventDefault();
        invoke('quit').catch(() => {});
    } else if (e.key === 'Escape' && rulesOpen.value) {
        // the editor is a sheet over the pane: Escape puts it away, not the window
        e.preventDefault();
        rulesOpen.value = false;
    } else if (e.key === 'Escape' || (command && e.key.toLowerCase() === 'w')) {
        e.preventDefault();
        close();
    }
};

const unlisten: UnlistenFn[] = [];
onMounted(() => {
    window.addEventListener('keydown', onKeydown);
    window.addEventListener('storage', onStored);
    fit();
    getVersion()
        .then((v) => (appVersion.value = v))
        .catch(() => {});
    if (connected.value) {
        api.me()
            .then((u) => (me.value = u))
            .catch(() => {});
    }
    invoke<{ supported: boolean; command: string }>('shortcut_support')
        .then((support) => (shortcutSupport.value = support))
        .catch(() => {});
    // quietly, so the build row offers a waiting update without being asked
    void checkForUpdates(false);
    // already open when something asks for a tab again
    listen<string>('settings-tab', (e) => {
        if ((TABS as readonly string[]).includes(e.payload)) tab.value = e.payload as Tab;
    }).then((off) => unlisten.push(off));
    listen<ShortcutAction[]>('shortcuts-refused', (e) => {
        shortcutRefused.value = Object.fromEntries(e.payload.map((action) => [action, true]));
    }).then((off) => unlisten.push(off));
    listen<boolean>('live-state', (e) => (live.value = e.payload))
        .then((off) => {
            unlisten.push(off);
            return emitTo('main', 'settings-opened');
        })
        .catch(() => {});
});
onUnmounted(() => {
    window.removeEventListener('keydown', onKeydown);
    window.removeEventListener('storage', onStored);
    unlisten.forEach((off) => off());
});
</script>

<template>
    <div class="settings-window">
        <!-- The window's own bar: the pane's name over a row of panes, as a Mac
             settings window has it. On macOS it is drawn under the traffic
             lights (the title bar is an overlay) and drags the window. -->
        <header class="bar" data-tauri-drag-region>
            <div class="bar-title" data-tauri-drag-region>{{ title }}</div>
            <div class="panes" role="tablist" :aria-label="t('footer.settings')" data-tauri-drag-region @keydown="onTabKeydown">
                <button
                    v-for="name in TABS"
                    :id="`settings-tab-${name}`"
                    :key="name"
                    class="pane-tab"
                    :class="{ selected: tab === name }"
                    type="button"
                    role="tab"
                    :aria-selected="tab === name"
                    :aria-controls="`settings-panel-${name}`"
                    :tabindex="tab === name ? 0 : -1"
                    @click="tab = name"
                >
                    <svg v-if="name === 'preferences'" viewBox="0 0 16 16" aria-hidden="true">
                        <path d="M8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M3.4 12.6l1.4-1.4M11.2 4.8l1.4-1.4" stroke-width="1.7" />
                        <circle cx="8" cy="8" r="3.5" stroke-width="1.5" />
                    </svg>
                    <svg v-else-if="name === 'shortcuts'" viewBox="0 0 16 16" aria-hidden="true">
                        <rect x="1.25" y="3.75" width="13.5" height="8.5" rx="2" stroke-width="1.3" />
                        <path d="M4 6.6h.01M6.65 6.6h.01M9.35 6.6h.01M12 6.6h.01M4 9.6h.01M12 9.6h.01M6.3 9.6h3.4" stroke-width="1.5" />
                    </svg>
                    <svg v-else-if="name === 'focus'" viewBox="0 0 16 16" aria-hidden="true">
                        <circle cx="8" cy="8" r="6.2" stroke-width="1.3" />
                        <circle cx="8" cy="8" r="2.4" stroke-width="1.3" />
                    </svg>
                    <svg v-else viewBox="0 0 16 16" aria-hidden="true">
                        <circle cx="8" cy="5.4" r="2.8" stroke-width="1.3" />
                        <path d="M2.6 14c.5-2.9 2.6-4.4 5.4-4.4s4.9 1.500 5.400 4.400" stroke-width="1.3" />
                    </svg>
                    <span>{{ t(TAB_LABELS[name]) }}</span>
                </button>
            </div>
        </header>

        <div v-if="tab === 'preferences'" id="settings-panel-preferences" class="pane form" role="tabpanel" aria-labelledby="settings-tab-preferences">
            <label class="form-label" for="pref-appearance">{{ t('settings.appearance') }}</label>
            <div class="form-control">
                <select id="pref-appearance" v-model="prefs.appearance" class="popup">
                    <option value="system">{{ t('common.system') }}</option>
                    <option value="dark">{{ t('settings.dark') }}</option>
                    <option value="light">{{ t('settings.light') }}</option>
                </select>
            </div>
            <label class="form-label" for="pref-language">{{ t('settings.language') }}</label>
            <div class="form-control">
                <select id="pref-language" v-model="prefs.language" class="popup">
                    <option value="system">{{ t('common.system') }}</option>
                    <option v-for="l in SUPPORTED_LOCALES" :key="l" :value="l">{{ LOCALE_NAMES[l] ?? l }}</option>
                </select>
            </div>
            <label class="form-control check gap"><input v-model="prefs.showCodes" type="checkbox" /> {{ t('settings.showCodes') }}</label>
            <label class="form-control check"><input v-model="prefs.showUninvoiced" type="checkbox" /> {{ t('settings.showUninvoiced') }}</label>
            <label class="form-control check"><input v-model="prefs.showAmounts" type="checkbox" /> {{ t('settings.showAmounts') }}</label>
            <label class="form-control check"><input v-model="prefs.showBudgets" type="checkbox" /> {{ t('settings.showBudgets') }}</label>
            <!-- the Dock is macOS's; Windows has no taskbar button for a hidden tray popover to bring back -->
            <label v-if="appleKeys" class="form-control check"><input v-model="prefs.dock" type="checkbox" /> {{ t('settings.dock') }}</label>
            <label class="form-control check"><input v-model="prefs.hideOnBlur" type="checkbox" /> {{ t('settings.hideOnBlur') }}</label>
            <hr class="form-control rule" />
            <div class="form-control check">
                <label class="check"><input v-model="prefs.idleEnabled" type="checkbox" /> {{ t('settings.idleAfter') }}</label>
                <input v-model.number="prefs.idleMinutes" type="number" min="1" max="120" class="num" :disabled="!prefs.idleEnabled" :aria-label="t('settings.idleAfter')" />
                <span class="muted">{{ t('settings.min') }}</span>
            </div>
        </div>

        <!-- system-wide hotkeys; Rust registers them (src-tauri: set_shortcut) -->
        <div v-else-if="tab === 'shortcuts'" id="settings-panel-shortcuts" class="pane form hug" role="tabpanel" aria-labelledby="settings-tab-shortcuts">
            <template v-if="!shortcutSupport.supported">
                <template v-for="action in SHORTCUT_ACTIONS" :key="action">
                    <span class="form-label">{{ t(shortcutLabels[action]) }}</span>
                    <code class="form-control shortcut-command">{{ shortcutCommand(shortcutSupport.command, action) }}</code>
                </template>
            </template>
            <template v-for="action in shortcutSupport.supported ? SHORTCUT_ACTIONS : []" :key="action">
                <span class="form-label">{{ t(shortcutLabels[action]) }}</span>
                <div class="form-control stack">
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
                        <button class="shortcut-clear" :class="{ empty: !prefs.shortcuts[action] }" :title="t('settings.clearShortcut')" @click="clearShortcut(action)"><Icon name="close" :size="9" /></button>
                    </span>
                    <span v-if="shortcutTaken[action]" class="shortcut-taken">{{ t('settings.shortcutTaken') }}</span>
                    <span v-else-if="shortcutRefused[action]" class="shortcut-taken">{{ t('settings.shortcutRefused') }}</span>
                </div>
            </template>
            <p class="form-wide note muted">{{ t(shortcutSupport.supported ? 'settings.shortcutsHint' : 'settings.shortcutsByCommand') }}</p>
        </div>

        <!-- focus tracking (board #401): opt-in, local only; Rust samples, the Insights window shows it -->
        <RulesEditor
            v-else-if="tab === 'focus' && rulesOpen"
            id="settings-panel-focus"
            role="tabpanel"
            aria-labelledby="settings-tab-focus"
            :rules="focusRuleRows"
            :projects="projects"
            @assign="assignFocusRules"
            @remove="dropFocusRules"
            @close="rulesOpen = false"
        />
        <div v-else-if="tab === 'focus'" id="settings-panel-focus" class="pane form" role="tabpanel" aria-labelledby="settings-tab-focus">
            <!-- the pane is one feature, so it opens with that feature's switch: on or off, and what follows is how -->
            <div class="form-wide master">
                <label class="master-row">
                    <span class="master-text">
                        <span>{{ focusEnable.title }}</span>
                        <span v-if="focusEnable.note" class="note muted">{{ focusEnable.note }}</span>
                    </span>
                    <input v-model="prefs.focusEnabled" type="checkbox" role="switch" class="switch" :disabled="!focusSupported" />
                </label>
                <span v-if="!focusSupported" class="note muted">{{ t('focus.unsupported') }}</span>
                <span v-if="focusAsk" class="note">
                    {{ t(focusAsk.text) }}
                    <button v-if="focusAsk.button" class="push small" @click="requestFocusTitles">{{ t(focusAsk.button) }}</button>
                </span>
            </div>
            <label class="form-label" for="pref-focus-min">{{ t('focus.minSeconds') }}</label>
            <div class="form-control check">
                <input id="pref-focus-min" v-model.number="prefs.focusMinSeconds" type="number" min="5" max="3600" class="num" />
                <span class="muted">{{ t('focus.seconds') }}</span>
            </div>
            <label class="form-label top" for="pref-focus-exclude">{{ t('focus.exclude') }}</label>
            <div class="form-control">
                <textarea id="pref-focus-exclude" v-model="prefs.focusExclude" rows="4" class="exclude" spellcheck="false"></textarea>
            </div>
            <!-- about what has been recorded, not how to record: at the pane's foot, where a window keeps what cannot be undone -->
            <div class="form-wide foot">
                <!-- the rules are a list of their own, however long it has grown: the count says how long -->
                <button class="push" :disabled="!focusRuleRows.length" @click="rulesOpen = true">
                    {{ t('focus.editRules') }}<span class="count">{{ focusRuleRows.length }}</span>
                </button>
                <button class="push" :class="{ danger: focusDelete === 'confirm' }" :disabled="focusDelete === 'done'" @click="deleteFocusHistory">
                    {{ focusDelete === 'confirm' ? t('focus.deleteConfirm') : focusDelete === 'done' ? t('focus.deleted') : t('focus.delete') }}
                </button>
            </div>
        </div>

        <!-- who is signed in, the way to the web app, the build and its updates -->
        <div v-else id="settings-panel-account" class="pane account" role="tabpanel" aria-labelledby="settings-tab-account">
            <div v-if="me" class="who">
                <strong>{{ me.name }}</strong>
                <span class="muted">{{ me.email }}</span>
            </div>
            <div class="buttons">
                <button class="push" @click="openUrl(auth.workspace || CENTRAL_URL)">{{ t('settings.openDashboard') }}</button>
                <button v-if="connected" class="push" @click="disconnect">{{ t('settings.disconnect') }}</button>
            </div>
            <hr class="rule" />
            <div class="build">
                <span class="muted">{{ appVersion ? `Zebu ${appVersion}` : 'Zebu' }}<span v-if="live" class="live-dot" :title="t('settings.live')" /></span>
                <button v-if="updateStatus === 'available'" class="push" @click="installUpdate">{{ t('update.installVersion', { version: updateVersion }) }}</button>
                <span v-else-if="updateStatus === 'checking'" class="muted">{{ t('update.checking') }}</span>
                <span v-else-if="updateStatus === 'downloading'" class="muted">{{ t('update.downloading') }}{{ updateProgress !== null ? ` ${updateProgress}%` : '' }}</span>
                <span v-else-if="updateStatus === 'installing'" class="muted">{{ t('update.installing') }}</span>
                <!-- a Linux package install: the system brings the updates -->
                <span v-else-if="updateStatus === 'system'" class="muted">{{ t('update.bySystem') }}</span>
                <button v-else-if="updateStatus === 'restart'" class="push" @click="restartToUpdate">{{ t('update.restart') }}</button>
                <!-- a finished check is itself the button to check again -->
                <button v-else-if="updateStatus === 'upToDate'" class="push" :title="t('update.check')" @click="checkForUpdates(true)">{{ t('update.upToDate') }}</button>
                <button v-else-if="updateStatus === 'error'" class="push" :title="t('update.check')" @click="checkForUpdates(true)">{{ t('update.failed') }}</button>
                <button v-else class="push" @click="checkForUpdates(true)">{{ t('update.check') }}</button>
                <button class="push" :aria-expanded="notesOpen" @click="notesOpen = !notesOpen">{{ t('update.whatsNew') }}</button>
                <!-- a Mac quits from the menu bar item's menu or ⌘Q; elsewhere this is the way out -->
                <button v-if="!appleKeys" class="push" @click="invoke('quit')">{{ t('settings.quit') }}</button>
            </div>
            <ReleaseNotes v-if="notesOpen" class="notes" :releases="releaseLog" :current="appVersion" />
        </div>
    </div>
</template>

<style>
/* The window is sized to the pane on show, so the page is only as tall as its
   content (main.ts stamps data-window="settings" on <html>). It is an ordinary
   window with the system's frame: no rounded card of our own inside it. */
html[data-window='settings'],
html[data-window='settings'] body,
html[data-window='settings'] #app {
    height: auto;
}
html[data-window='settings'] body {
    background: var(--bg);
    border-radius: 0;
    overflow-y: auto;
}
</style>

<style scoped>
/* Laid out the way a system settings window is: a bar of panes, then a form
   whose labels end where its controls begin. The selected pane takes the
   app's green here and the system's accent colour on a Mac (src/mac.css). */
.settings-window {
    --pane-accent: var(--accent);
    font-size: 13px;
}
.bar {
    background: var(--bg-raised);
    border-bottom: 1px solid var(--border);
    padding: 8px 12px 6px;
}
/* the system's title bar says this everywhere but on a Mac, where the bar is the title bar */
.bar-title {
    display: none;
    text-align: center;
    font-weight: 600;
    line-height: 20px;
    margin: -2px 0 6px;
}
.panes {
    display: flex;
    justify-content: center;
    gap: 2px;
}
.pane-tab {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 3px;
    min-width: 72px;
    padding: 5px 10px 4px;
    border-radius: 6px;
    color: var(--muted);
    font-size: 11px;
    line-height: 1.2;
}
.pane-tab svg {
    width: 22px;
    height: 22px;
    fill: none;
    stroke: currentColor;
    stroke-linecap: round;
    stroke-linejoin: round;
}
.pane-tab:hover {
    background: color-mix(in srgb, var(--text) 6%, transparent);
}
.pane-tab.selected {
    background: color-mix(in srgb, var(--text) 9%, transparent);
    color: var(--pane-accent);
}
.pane-tab:focus-visible {
    outline: 2px solid var(--pane-accent);
    outline-offset: -2px;
}

.pane {
    padding: 20px 28px 22px;
}
.form {
    display: grid;
    grid-template-columns: minmax(0, 38%) minmax(0, 1fr);
    align-items: center;
    gap: 9px 10px;
}
/* Long labels beside narrow controls: columns as wide as what is in them, and the pair centred in the pane.
   With the shared 38% split the recorders stopped well short of the right edge and the pane read left-heavy. */
.form.hug {
    grid-template-columns: auto auto;
    justify-content: center;
}
.form-label {
    grid-column: 1;
    text-align: right;
    line-height: 1.3;
}
.form-label.top {
    align-self: start;
    padding-top: 4px;
}
.form-control {
    grid-column: 2;
    min-width: 0;
}
.form-control.gap {
    margin-top: 6px;
}
.form-control.stack {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 4px;
}
.form-wide {
    grid-column: 1 / -1;
    text-align: center;
    margin-top: 6px;
}
.check {
    display: flex;
    align-items: center;
    gap: 6px;
}
.note {
    font-size: 11px;
    line-height: 1.4;
}
.muted {
    color: var(--muted);
}

/* controls at a desktop's size, not a phone's */
.popup {
    width: 170px;
    padding: 2px 24px 2px 8px;
    border-radius: 6px;
    font-size: 13px;
    line-height: 18px;
    background-position: right 7px center;
    background-size: 10px;
}
.num {
    width: 52px;
    padding: 2px 6px;
    border-radius: 6px;
    font-size: 13px;
    text-align: right;
}
/* a number typed into a field, not a stepper squeezed beside it */
.num::-webkit-inner-spin-button,
.num::-webkit-outer-spin-button {
    -webkit-appearance: none;
    margin: 0;
}
.exclude {
    font-size: 12px;
    line-height: 1.4;
    padding: 4px 7px;
    border-radius: 6px;
    resize: none;
}
.push {
    padding: 2px 11px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg-raised);
    box-shadow: 0 0.5px 1px rgba(0, 0, 0, 0.12);
    font-size: 13px;
    line-height: 18px;
    white-space: nowrap;
}
.push:hover:not(:disabled) {
    background: color-mix(in srgb, var(--text) 5%, var(--bg-raised));
}
.push:active:not(:disabled) {
    background: color-mix(in srgb, var(--text) 10%, var(--bg-raised));
}
.push:disabled {
    color: var(--muted);
    cursor: default;
}
.push.danger {
    color: var(--danger);
}
.push.small {
    font-size: 11px;
    padding: 0 8px;
    margin-left: 4px;
}
/* A feature's own switch, at the head of its pane. Drawn, because the web
   has no switch: a pill that fills with the accent colour and a knob that
   crosses it. */
.master {
    display: flex;
    flex-direction: column;
    gap: 6px;
    text-align: left;
    margin: -4px 0 8px;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-raised);
}
.master-text {
    display: flex;
    flex-direction: column;
    gap: 1px;
}
.master-text .note {
    font-weight: 400;
}
.master-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    font-weight: 500;
}
/* three classes, to outrank the system checkbox src/mac.css asks for */
.settings-window .master .switch {
    -webkit-appearance: none;
    appearance: none;
    flex: none;
    position: relative;
    width: 36px;
    height: 20px;
    padding: 0;
    border: none;
    border-radius: 10px;
    background: color-mix(in srgb, var(--text) 18%, transparent);
    cursor: pointer;
    transition: background 0.15s;
}
.settings-window .master .switch::before {
    content: '';
    position: absolute;
    top: 2px;
    left: 2px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.3);
    transition: transform 0.15s;
}
.settings-window .master .switch:checked {
    background: var(--pane-accent);
}
.settings-window .master .switch:checked::before {
    transform: translateX(16px);
}
.settings-window .master .switch:disabled {
    opacity: 0.5;
    cursor: default;
}
.foot {
    display: flex;
    justify-content: space-between;
    margin-top: 6px;
    padding-top: 12px;
    border-top: 1px solid var(--border);
}
.count {
    margin-left: 7px;
    padding: 0 6px;
    border-radius: 8px;
    background: color-mix(in srgb, var(--text) 10%, transparent);
    color: var(--muted);
    font-size: 11px;
    font-variant-numeric: tabular-nums;
}

.account {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
}
.who {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    user-select: text;
    -webkit-user-select: text;
}
.who strong {
    font-size: 15px;
}
.buttons,
.build {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: 8px 10px;
}
.notes {
    align-self: stretch;
}
.rule {
    width: 100%;
    border: none;
    border-top: 1px solid var(--border);
}
</style>
