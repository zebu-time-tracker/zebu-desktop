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
import ProjectPicker from './ProjectPicker.vue';
import { api, auth, CENTRAL_URL, toDateString, type ProjectOption } from './api';
import { isApplePlatform } from './entryForm';
import { contentHeight } from './fitWindow';
import { focusAccessNote, type FocusAccess } from './focusAccess';
import { loadRules, putRule, removeRule, RULES_KEY, rulesFor, sortedRules, storeRules, type FocusRule } from './focusRules';
import { intlLocale, LOCALE_NAMES, SUPPORTED_LOCALES } from './i18n';
import { shortcutLabels, useShortcutRows } from './shortcutRows';
import { accelerator, formatAccelerator, SHORTCUT_ACTIONS, shortcutCommand, superKeyName, type ShortcutAction } from './shortcuts';
import { checkForUpdates, installUpdate, restartToUpdate, updateProgress, updateReleases, updateStatus, updateVersion } from './updater';
import { mergeReleases } from './releaseLog';
import releases from './releases.json';
import ReleaseNotes from './ReleaseNotes.vue';
import { usePrefs } from './usePrefs';

const { t } = useI18n();

const platformName = (navigator as Navigator & { userAgentData?: { platform?: string } }).userAgentData?.platform || navigator.platform;
const appleKeys = isApplePlatform(platformName);

const prefs = usePrefs();

// ---- tabs ------------------------------------------------------------------

const TABS = ['preferences', 'shortcuts', 'focus'] as const;
type Tab = (typeof TABS)[number];
const TAB_LABELS: Record<Tab, string> = {
    preferences: 'settings.tabSettings',
    shortcuts: 'settings.tabShortcuts',
    focus: 'focus.tab',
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

const WIDTH = 480; // SETTINGS_WIDTH in lib.rs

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
        await win.setSize(new LogicalSize(WIDTH, contentHeight()));
        if (shown) return;
        shown = true;
        await win.show();
        await win.setFocus();
    } catch {
        /* a plain browser: nothing to size */
    }
};

const setTitle = () => {
    document.title = t('footer.settings');
    try {
        getCurrentWindow()
            .setTitle(t('footer.settings'))
            .catch(() => {});
    } catch {
        /* not inside Tauri */
    }
};
watch(intlLocale, setTitle, { immediate: true });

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
const releaseLog = computed(() => mergeReleases(updateReleases.value, releases));
const notesOpen = ref(false);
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
const changeFocusRule = (rule: FocusRule, projectId: string) => {
    if (projectId) saveFocusRules(putRule(loadRules(), { ...rule, project_id: projectId }));
};
const dropFocusRule = (rule: FocusRule) => saveFocusRules(removeRule(loadRules(), rule));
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
watch(tab, () => (recording.value = null));

// every height the window can have: the tab, what a tab grows by, the language
watch([tab, focusRules, focusAsk, focusSupported, shortcutSupport, shortcutTaken, shortcutRefused, me, updateStatus, notesOpen, intlLocale], fit, { flush: 'post' });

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
    const command = appleKeys ? e.metaKey : e.ctrlKey;
    if (command && e.key.toLowerCase() === 'q') {
        e.preventDefault();
        invoke('quit').catch(() => {});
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
        <!-- who is signed in, with the way out to the web app across from them (board #516) -->
        <div class="settings-head">
            <div v-if="me" class="settings-user">
                <strong>{{ me.name }}</strong>
                <span class="muted">{{ me.email }}</span>
            </div>
            <button class="link settings-dashboard" @click="openUrl(auth.workspace || CENTRAL_URL)">{{ t('settings.openDashboard') }}</button>
        </div>
        <hr class="sep" />
        <div class="pref-tabs" role="tablist" :aria-label="t('footer.settings')" @keydown="onTabKeydown">
            <button
                v-for="name in TABS"
                :id="`settings-tab-${name}`"
                :key="name"
                class="pref-tab"
                :class="{ selected: tab === name }"
                type="button"
                role="tab"
                :aria-selected="tab === name"
                :aria-controls="`settings-panel-${name}`"
                :tabindex="tab === name ? 0 : -1"
                @click="tab = name"
            >
                {{ t(TAB_LABELS[name]) }}
            </button>
        </div>

        <div v-if="tab === 'preferences'" id="settings-panel-preferences" class="pref-panel" role="tabpanel" aria-labelledby="settings-tab-preferences">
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
        <div v-else-if="tab === 'focus'" id="settings-panel-focus" class="pref-panel" role="tabpanel" aria-labelledby="settings-tab-focus">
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
                        :projects="projects"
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
                <button class="link update-link" :aria-expanded="notesOpen" @click="notesOpen = !notesOpen">{{ t('update.whatsNew') }}</button>
            </span>
            <span class="build-right">
                <button v-if="connected" class="link small-link" @click="disconnect">{{ t('settings.disconnect') }}</button>
                <button class="link small-link" @click="invoke('quit')">{{ t('settings.quit') }}</button>
            </span>
        </div>
        <ReleaseNotes v-if="notesOpen" class="settings-notes" :releases="releaseLog" :current="appVersion" />
    </div>
</template>

<style>
/* The window is sized to the tab on show, so the page is only as tall as its
   content (main.ts stamps data-window="settings" on <html>). It is an ordinary
   window with the system's frame: no rounded card of our own inside it. */
html[data-window='settings'],
html[data-window='settings'] body,
html[data-window='settings'] #app {
    height: auto;
}
html[data-window='settings'] body {
    background: var(--bg-raised);
    border-radius: 0;
}
</style>

<style scoped>
.settings-window {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 16px 18px 14px;
}
.link {
    color: var(--accent);
    text-align: left;
    padding: 0;
}
.link.danger {
    color: var(--danger);
}
.muted {
    color: var(--muted);
}
</style>
