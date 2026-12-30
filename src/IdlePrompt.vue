<script setup lang="ts">
// The idle prompt, in its own always-on-top window.
//
// It used to be a callout absolutely positioned inside the timer list, which
// the window frame clipped: a running entry near the bottom of a long list
// pushed the prompt out of sight and it had to be scrolled to. As its own OS
// window it is placed against the running entry's stop button but clamped to
// the monitor, so it is always fully visible.
//
// The window is a dumb presenter: Rust hands it the minutes away
// (`idle_prompt_data`, the server's count) and takes back the button pressed
// (`resolve_idle_prompt`), which reaches the main window as an `idle-choice`
// event. What each answer does — every one goes to the server — stays in
// App.vue and src/idle.ts.

import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue';
import Icon from './Icon.vue';
import { useI18n } from 'vue-i18n';
import { formatSpan } from './api';
import { contentHeight, onWidthChange } from './fitWindow';
import { intlLocale, setLocalePreference } from './i18n';
import { awayEnds, IDLE_LATER, type IdleChoice, type IdleDetail } from './idle';

const { t } = useI18n();

const minutes = ref(1);
const detail = ref<IdleDetail | null>(null);
/**
 * The absence as "12h 43m" rather than "763 minutes" — a raw minute count is
 * hard to read once an absence runs past an hour.
 */
const duration = computed(() => formatSpan(minutes.value));
const heading = computed(() => t('idle.title', { duration: duration.value }));
/** When the person was away: "12:40 to 13:24", or how many absences between two times. */
const when = computed(() => {
    const d = detail.value;
    const ends = d && awayEnds(d.since, d.until, intlLocale.value);
    if (!d || !ends) return '';
    return d.absences > 1 ? t('idle.absences', { count: d.absences, ...ends }) : t('idle.range', ends);
});

/** The four answers, in the order every Zebu app shows them. The first is the default (focused, so Enter picks it). */
const choices = computed<{ choice: IdleChoice; label: string }[]>(() => [
    { choice: 'continue', label: t('idle.continue', { duration: duration.value }) },
    { choice: 'stop', label: t('idle.stop', { duration: duration.value }) },
    { choice: 'new_entry', label: t('idle.newEntry', { duration: duration.value }) },
    { choice: 'ignore', label: t('idle.keep') },
]);

/** Theme and language are the main window's preferences; both windows share localStorage. */
const applyPrefs = () => {
    try {
        const prefs = JSON.parse(localStorage.getItem('zebu.prefs') ?? '{}');
        if (prefs.appearance && prefs.appearance !== 'system') document.documentElement.dataset.theme = prefs.appearance;
        else delete document.documentElement.dataset.theme;
        setLocalePreference(prefs.language ?? 'system');
    } catch {
        /* defaults are fine */
    }
};

/** Measured, not guessed: translated labels wrap to two lines in some locales. */
const fit = () => invoke('fit_idle_prompt', { height: contentHeight() }).catch(() => {});

/** Load the absence Rust is asking about, then let it size and reveal the window. */
const load = async () => {
    applyPrefs();
    const asked = await invoke<{ minutes: number; detail: IdleDetail | null } | null>('idle_prompt_data').catch(() => null);
    if (asked) {
        minutes.value = asked.minutes;
        detail.value = asked.detail;
    }
    await nextTick();
    document.querySelector<HTMLButtonElement>('.idle-choice.primary')?.focus();
    fit();
};

// With the total this window is showing: the main window may already hold a
// newer one, and the answer is to the one that was read.
const answer = (choice: IdleChoice | typeof IDLE_LATER) => invoke('resolve_idle_prompt', { choice, minutes: minutes.value }).catch(() => {});

/** Where the card points at its timer: along its top or bottom edge, as Rust placed the window. */
const pointer = ref<{ x: number; bottom: boolean } | null>(null);

let unlisten: (() => void) | null = null;
let unpoint: (() => void) | null = null;
let unfit: (() => void) | null = null;
const onKeydown = (e: KeyboardEvent) => {
    if (e.key === 'Escape') answer(IDLE_LATER);
};
onMounted(() => {
    window.addEventListener('keydown', onKeydown);
    listen<{ x: number; bottom: boolean } | null>('idle-prompt-pointer', (e) => (pointer.value = e.payload)).then((off) => (unpoint = off));
    load();
    unfit = onWidthChange(fit);
    // the window is reused for the next absence, so re-read on every show
    listen('idle-prompt-show', load).then((off) => (unlisten = off));
});
onUnmounted(() => {
    window.removeEventListener('keydown', onKeydown);
    unlisten?.();
    unpoint?.();
    unfit?.();
});
</script>

<template>
    <div class="idle" role="dialog" :aria-label="heading">
        <span v-if="pointer" :class="['idle-pointer', { bottom: pointer.bottom }]" :style="{ left: `${pointer.x}px` }" aria-hidden="true"></span>
        <button class="idle-later" :title="t('idle.later')" :aria-label="t('idle.later')" @click="answer(IDLE_LATER)"><Icon name="close" :size="11" /></button>
        <!-- no project: the prompt hangs from the amber row that names it -->
        <div class="idle-head">
            <p class="idle-heading">{{ heading }}</p>
            <p v-if="when" class="idle-when">{{ when }}</p>
        </div>
        <div class="idle-choices">
            <button v-for="c in choices" :key="c.choice" :class="['idle-choice', { primary: c.choice === 'continue', quiet: c.choice === 'ignore' }]" @click="answer(c.choice)">
                {{ c.label }}
            </button>
        </div>
    </div>
</template>

<style>
/* Only this window: it is sized to its content, so nothing stretches to 100%.
   main.ts stamps data-window="idle" on <html>; the main window is untouched. */
html[data-window='idle'],
html[data-window='idle'] body,
html[data-window='idle'] #app {
    height: auto;
}
/* The window is see-through and larger than the card, with room for the
   pointer and the shadow: IDLE_PAD and IDLE_PAD_TOP in src-tauri/src/lib.rs.
   <body> is measured without this margin, so it is the card's own height. */
html[data-window='idle'],
html[data-window='idle'] body {
    background: transparent;
    overflow: visible;
}
html[data-window='idle'] {
    overflow: hidden;
}
html[data-window='idle'] body {
    margin: 8px 14px 14px;
}
</style>

<style scoped>
.idle {
    position: relative;
    display: flex;
    flex-direction: column;
    padding: 14px;
    border: 1px solid var(--warn);
    border-radius: 6px;
    background: var(--bg-raised);
    box-shadow: 0 3px 10px rgba(0, 0, 0, 0.28);
}
.idle-pointer {
    position: absolute;
    top: -5px;
    width: 8px;
    height: 8px;
    /* `left` is measured from the card's outer edge */
    margin-left: -5px;
    border: 1px solid var(--warn);
    border-right: 0;
    border-bottom: 0;
    background: var(--bg-raised);
    transform: rotate(45deg);
}
.idle-pointer.bottom {
    top: auto;
    bottom: -5px;
    transform: rotate(225deg);
}
.idle-head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: 1px 10px;
    padding-right: 24px;
}
.idle-heading {
    margin: 0;
    font-size: 14px;
    font-weight: 700;
    line-height: 1.3;
    color: var(--text);
}
.idle-when {
    margin: 0;
    font-size: 12px;
    line-height: 1.35;
    color: var(--text);
    overflow-wrap: anywhere;
    font-variant-numeric: tabular-nums;
}
/* puts the question away without answering it */
.idle-later {
    display: flex;
    align-items: center;
    justify-content: center;
    position: absolute;
    top: 6px;
    right: 6px;
    width: 28px;
    height: 28px;
    border-radius: 6px;
    font-size: 18px;
    line-height: 1;
    color: var(--text);
}
.idle-later:hover {
    background: var(--warn-soft);
}
.idle-choices {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 12px;
}
.idle-choice {
    width: 100%;
    padding: 8px 12px;
    border: 1px solid var(--border);
    border-radius: 4px;
    background: var(--bg-input);
    color: var(--text);
    font-weight: 500;
    line-height: 1.3;
}
.idle-choice.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
    font-weight: 600;
}
.idle-choice.quiet {
    border-color: transparent;
    background: transparent;
    color: var(--text);
}
</style>
