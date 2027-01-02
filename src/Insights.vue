<script setup lang="ts">
// Insights, in its own window.
//
// This was an overlay absolutely positioned inside the 380x330 popover, where
// six stat tiles, the uninvoiced breakdown and two charts had to scroll inside
// a couple of hundred pixels. As its own borderless window (created in
// src-tauri/src/lib.rs, placed beside the popover) it is sized to what its
// content measures, so all of it is on screen at once.
//
// The panel is self-sufficient: it fetches the summary itself, and the day's
// timesheet for the running timer, so its tiles and charts count up with the
// clock exactly as they did inside App.vue.

import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { api, elapsedMinutes, formatDurationHuman, formatMinutes, toDateString, type Entry, type Summary } from './api';
import { contentHeight, onWidthChange } from './fitWindow';
import FocusPanel from './FocusPanel.vue';
import Icon from './Icon.vue';
import { intlLocale, setLocalePreference } from './i18n';
import { readInsightsView, type InsightsView } from './insightsView';
import { liveSummary as withRunning } from './summary';

const { t } = useI18n();

const summary = ref<Summary | null>(null);
const running = ref<Entry | null>(null);
const now = ref(Date.now());
/** The summary, or where today went (focus tracking, when it is on). */
const view = ref<InsightsView>('summary');

/** Theme and language are the main window's preferences; both windows share localStorage. */
const applyPrefs = () => {
    try {
        const prefs = JSON.parse(localStorage.getItem('zebu.prefs') ?? '{}');
        if (prefs.appearance && prefs.appearance !== 'system') document.documentElement.dataset.theme = prefs.appearance;
        else delete document.documentElement.dataset.theme;
        setLocalePreference(prefs.language ?? 'system');
        view.value = readInsightsView(!!prefs.focusEnabled);
    } catch {
        /* defaults are fine */
    }
};

const loadSummary = async () => {
    try {
        summary.value = await api.summary();
    } catch {
        /* the panel just stays empty */
    }
};

// The timesheet carries whatever is running, whichever day it belongs to —
// the live minutes the tiles and charts add on top of the server's summary.
const loadRunning = async () => {
    try {
        running.value = (await api.timesheet(todayStr())).running;
    } catch {
        /* leave the last known timer in place */
    }
};

const todayStr = () => toDateString(new Date());

// Minutes the running timer has accrued beyond the stored `minutes` the
// server summed — added to every total the timer belongs in, on each tick.
const runningExtra = computed(() => (running.value ? Math.max(0, elapsedMinutes(running.value, now.value) - running.value.minutes) : 0));

// the server's banked summary plus the running timer's live minutes, so the
// tiles and charts count up with the clock instead of waiting for a stop
const liveSummary = computed<Summary | null>(() => (summary.value ? withRunning(summary.value, running.value, runningExtra.value, todayStr()) : null));

const chartMax = computed(() => Math.max(...(liveSummary.value?.month_by_day ?? [0]), 60));
const lastYear = computed(() => liveSummary.value?.last_year_by_month ?? []);
const yearMax = computed(() => Math.max(...(liveSummary.value?.year_by_month ?? [0]), ...lastYear.value, 60));
// From the ticking clock, so a window left open past midnight moves its marker.
const todayIndex = computed(() => new Date(now.value).getDate() - 1);
const thisMonthIndex = computed(() => new Date(now.value).getMonth());
const monthLabel = computed(() => new Date(now.value).toLocaleDateString(intlLocale.value, { month: 'long' }));
const yearLabel = computed(() => new Date(now.value).getFullYear());

const chartHover = ref<{ kind: 'day' | 'month'; i: number; m: number } | null>(null);
const chartTip = computed(() => {
    const h = chartHover.value;
    if (!h) return '';
    if (h.kind === 'day') {
        const d = new Date(new Date().getFullYear(), new Date().getMonth(), h.i + 1);
        return `${d.toLocaleDateString(intlLocale.value, { weekday: 'short', month: 'short', day: 'numeric' })}: ${formatMinutes(h.m)}`;
    }
    const month = (year: number) => new Date(year, h.i, 1).toLocaleDateString(intlLocale.value, { month: 'short', year: 'numeric' });
    const shown = `${month(yearLabel.value)}: ${formatMinutes(h.m)}`;
    return h.i < lastYear.value.length ? `${shown}\n${month(yearLabel.value - 1)}: ${formatMinutes(lastYear.value[h.i])}` : shown;
});
const tipLeft = (i: number, count: number) => `min(max(${(((i + 0.5) / count) * 100).toFixed(1)}%, 16%), 84%)`;

/**
 * Fetch, then hand Rust the height this content needs — which is also what
 * reveals the window, so it never flashes at the wrong size. A refresh while
 * the panel is up only resizes it (see place_insights).
 */
const load = async () => {
    applyPrefs();
    await Promise.all([loadSummary(), loadRunning()]);
    now.value = Date.now();
    await nextTick();
    invoke('fit_insights', { height: contentHeight() }).catch(() => {});
};

/** Re-measure after the content changed height (the focus list loading). */
const refit = async () => {
    await nextTick();
    invoke('fit_insights', { height: contentHeight() }).catch(() => {});
};

const close = () => invoke('close_insights').catch(() => {});

const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Escape') close();
};

let tick: ReturnType<typeof setInterval> | null = null;
let refreshLoop: ReturnType<typeof setInterval> | null = null;
let unlisten: (() => void) | null = null;

let unfit: (() => void) | null = null;
onMounted(() => {
    load();
    unfit = onWidthChange(refit);
    // the window is reused, so re-read whenever it is opened again
    listen('insights-show', load).then((off) => (unlisten = off));
    tick = setInterval(() => (now.value = Date.now()), 15000);
    refreshLoop = setInterval(load, 20000);
    window.addEventListener('keydown', onKey);
});
onUnmounted(() => {
    unlisten?.();
    unfit?.();
    if (tick) clearInterval(tick);
    if (refreshLoop) clearInterval(refreshLoop);
    window.removeEventListener('keydown', onKey);
});
</script>

<template>
    <div class="insights" role="dialog" :aria-label="view === 'focus' ? t('focus.tab') : t('header.insights')">
        <header class="insights-head">
            <span class="insights-title">{{ view === 'focus' ? t('focus.tab') : t('header.insights') }}</span>
            <button class="insights-close" :title="t('common.close')" :aria-label="t('common.close')" @click="close"><Icon name="close" :size="11" /></button>
        </header>

        <FocusPanel v-if="view === 'focus'" @changed="refit" />
        <template v-else-if="liveSummary">
            <div class="summary-grid">
                <div><span>{{ t('summary.hoursToday') }}</span><strong>{{ formatMinutes(liveSummary.today) }}</strong></div>
                <div><span>{{ t('summary.hoursYesterday') }}</span><strong>{{ formatMinutes(liveSummary.yesterday) }}</strong></div>
                <div><span>{{ t('summary.hoursThisWeek') }}</span><strong>{{ formatMinutes(liveSummary.this_week) }}</strong></div>
                <div><span>{{ t('summary.hoursLastWeek') }}</span><strong>{{ formatMinutes(liveSummary.last_week) }}</strong></div>
                <div><span>{{ t('summary.hoursThisMonth') }}</span><strong>{{ formatMinutes(liveSummary.this_month) }}</strong></div>
                <div><span>{{ t('summary.billableThisMonth') }}</span><strong>{{ liveSummary.billable_pct_month }}%</strong></div>
            </div>
            <hr class="sep" />
            <div class="summary-uninv">
                <p class="uninv-title">{{ t('summary.uninvoicedThisMonth') }}</p>
                <div class="uninv-row"><span>{{ t('summary.time') }}</span><strong>{{ formatDurationHuman(liveSummary.uninvoiced_minutes) }}</strong></div>
                <div v-for="(cents, cur) in liveSummary.uninvoiced_amounts" :key="cur" class="uninv-row">
                    <span>{{ cur }}</span>
                    <strong>{{ (cents / 100).toLocaleString(intlLocale, { maximumFractionDigits: 0 }) }}</strong>
                </div>
                <div v-if="liveSummary.uninvoiced_total" class="uninv-row uninv-total">
                    <span>{{ t('summary.approxTotal', { currency: liveSummary.base_currency }) }}</span>
                    <strong>{{ (liveSummary.uninvoiced_total / 100).toLocaleString(intlLocale, { maximumFractionDigits: 0 }) }}</strong>
                </div>
            </div>
            <div class="mini-chart" @mouseleave="chartHover = null">
                <span
                    v-for="(m, i) in liveSummary.month_by_day"
                    :key="i"
                    :class="{ today: i === todayIndex, hovered: chartHover?.kind === 'day' && chartHover.i === i }"
                    @mouseenter="chartHover = { kind: 'day', i, m }"
                >
                    <i :style="{ height: `${Math.max(4, (m / chartMax) * 100)}%` }"></i>
                </span>
                <div v-if="chartHover?.kind === 'day'" class="chart-tip" :style="{ left: tipLeft(chartHover.i, liveSummary.month_by_day.length) }">
                    {{ chartTip }}
                </div>
            </div>
            <p class="muted chart-caption">{{ t('summary.hoursPerDay', { month: monthLabel }) }}</p>
            <div class="mini-chart" @mouseleave="chartHover = null">
                <span
                    v-for="(m, i) in liveSummary.year_by_month"
                    :key="i"
                    :class="{ today: i === thisMonthIndex, hovered: chartHover?.kind === 'month' && chartHover.i === i }"
                    @mouseenter="chartHover = { kind: 'month', i, m }"
                >
                    <i :style="{ height: `${Math.max(4, (m / yearMax) * 100)}%` }"></i>
                    <!-- last year as a line at its level, as on the web dashboard -->
                    <b v-if="i < lastYear.length" :style="{ bottom: `${(lastYear[i] / yearMax) * 100}%` }"></b>
                </span>
                <div v-if="chartHover?.kind === 'month'" class="chart-tip" :style="{ left: tipLeft(chartHover.i, 12) }">
                    {{ chartTip }}
                </div>
            </div>
            <p class="muted chart-caption">{{ t('summary.hoursPerMonth', { year: yearLabel }) }}<span v-if="lastYear.length" class="last-year"><b></b>{{ yearLabel - 1 }}</span></p>
        </template>
        <p v-else class="muted insights-loading">{{ t('common.loading') }}</p>
    </div>
</template>

<style>
/* Only this window: it is sized to its content, so nothing stretches to 100%.
   main.ts stamps data-window="insights" on <html>; the main window is untouched. */
html[data-window='insights'],
html[data-window='insights'] body,
html[data-window='insights'] #app {
    height: auto;
}
html[data-window='insights'] body {
    background: var(--bg-raised);
    border: 1px solid var(--border);
    border-radius: 12px;
    /* The window is sized to this content, so there is normally nothing to
       scroll. On a display too short for the whole panel Rust caps the window
       at the work area (see insights_height) — the overflow has to be reachable
       then, rather than sliced off at the bottom edge. */
    overflow-x: hidden;
    overflow-y: auto;
    overscroll-behavior: contain;
}
</style>

<style scoped>
.insights {
    display: flex;
    flex-direction: column;
    padding: 14px 18px 18px;
}
.insights-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 14px;
}
.insights-title {
    font-size: 14px;
    font-weight: 700;
}
.insights-close {
    display: flex;
    align-items: center;
    color: var(--muted);
    padding: 6px 7px;
    border-radius: 6px;
}
.insights-close:hover {
    background: var(--accent-soft);
    color: var(--text);
}
.insights-loading {
    text-align: center;
    padding: 40px 0;
}

/* ---- stat tiles ---- */
.summary-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 14px 18px;
}
.summary-grid div {
    display: flex;
    flex-direction: column;
    gap: 2px;
}
.summary-grid span {
    color: var(--muted);
    font-size: 11px;
}
.summary-grid strong {
    font-size: 19px;
    font-variant-numeric: tabular-nums;
}
.sep {
    border: none;
    border-top: 1px solid var(--border);
    margin: 14px 0 12px;
}

/* ---- uninvoiced this month ---- */
.uninv-title {
    color: var(--muted);
    font-size: 11px;
    margin: 0 0 8px;
}
.uninv-total {
    border-top: 1px solid var(--border);
    margin-top: 4px;
    padding-top: 4px;
}
.uninv-row {
    display: flex;
    justify-content: space-between;
    font-size: 12px;
    line-height: 1.7;
}
.uninv-row strong {
    font-variant-numeric: tabular-nums;
}
.uninv-row span {
    color: var(--muted);
}

/* ---- charts: taller here than they could be in the popover ---- */
.mini-chart {
    position: relative;
    display: flex;
    align-items: flex-end;
    gap: 2px;
    height: 60px;
    margin-top: 22px; /* room for the hover tooltip above the tallest bar */
}
.mini-chart span {
    position: relative;
    flex: 1;
    height: 100%;
    display: flex;
    align-items: flex-end; /* full-height hover column; the bar sits at the bottom */
}
.mini-chart span i {
    display: block;
    width: 100%;
    background: var(--border);
    border-radius: 2px 2px 0 0;
}
/* drawn over the bar, edged in the window's colour so it reads across one */
.mini-chart span b {
    position: absolute;
    left: -0.5px;
    right: -0.5px;
    height: 2px;
    border-radius: 1px;
    background: var(--muted);
    box-shadow: 0 0 0 1px var(--bg-raised);
    transform: translateY(50%);
}
.mini-chart span.today i {
    background: var(--accent);
}
.mini-chart span.hovered i {
    background: var(--text);
}
.mini-chart span.today.hovered i {
    background: var(--accent);
    filter: brightness(1.25);
}
.chart-tip {
    position: absolute;
    bottom: calc(100% + 4px);
    transform: translateX(-50%);
    background: var(--bg-input);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 2px 8px;
    font-size: 10px;
    white-space: pre;
    pointer-events: none;
    z-index: 5;
}
.chart-caption {
    font-size: 10px;
    margin: 6px 0 0;
    text-align: center;
}
.last-year {
    margin-left: 10px;
    white-space: nowrap;
}
.last-year b {
    display: inline-block;
    width: 10px;
    height: 2px;
    margin-right: 4px;
    border-radius: 1px;
    background: currentColor;
    vertical-align: 0.3em;
}
.muted {
    color: var(--muted);
}
</style>
