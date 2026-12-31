<script setup lang="ts">
import { openUrl } from '@tauri-apps/plugin-opener';
import { useI18n } from 'vue-i18n';
import type { ProjectStats } from './api';
import { budgetLevel, formatHours } from './entryStats';
import { vFullText } from './fullText';
import { intlLocale } from './i18n';
import { vTip } from './tip';

// What an entry is about: [code] project, client, task — notes, totals. The
// same on a row of the list and on the card above it, which stands for a row.
defineProps<{
    project: string | null;
    code?: string | null;
    client?: string | null;
    task: string | null;
    notes: string | null;
    waiting?: string;
    waitingNow?: boolean;
    /** "Ended Dec 23", when that is why the entry cannot be started again. */
    ended?: string;
    stats?: ProjectStats | null;
    /** A click anywhere but the link edits it. */
    editable?: boolean;
    /** The project in the browser; no link without one. */
    projectUrl?: string | null;
}>();
const emit = defineEmits<{ edit: [] }>();
const { t } = useI18n();
</script>

<template>
    <div class="entry-text" :class="{ editable }" :title="editable ? t('entry.edit') : undefined" @click="editable && emit('edit')">
        <span v-full-text="`${code ? `[${code}] ` : ''}${project ?? ''}`" class="entry-project">
            <!-- the code, the name (two lines at most, then "…", issue 531), the link -->
            <span class="entry-project-line">
                <span class="entry-name clamp2"><span v-if="code" class="entry-code">[{{ code }}] </span>{{ project }}</span>
                <!-- opens the project in the browser, never the edit sheet -->
                <button v-if="projectUrl" class="entry-open" :title="t('entry.viewProject')" :aria-label="t('entry.viewProject')" @click.stop="openUrl(projectUrl)">
                    <svg viewBox="0 0 16 16" width="11" height="11" aria-hidden="true">
                        <path d="M9 2.5h4.5V7M13.5 2.5 7 9M11.5 9.5v3a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1h3" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
                    </svg>
                </button>
            </span>
            <span v-if="waiting" class="entry-waiting" :class="{ live: waitingNow }">⏳ {{ waiting }}</span>
        </span>
        <span v-if="client" class="entry-client">{{ client }}</span>
        <span v-full-text="[task, notes].filter(Boolean).join(' — ')" class="entry-sub clamp2">{{ [task, notes].filter(Boolean).join(' — ') || '&nbsp;' }}</span>
        <span v-if="stats || ended" class="entry-stats">
            <span v-if="ended">{{ ended }}</span>
            <!-- a number each; the words are in the tooltip, which the dotted line points to -->
            <span v-if="stats" v-tip="`${t('entry.uninvoiced')}: ${formatHours(stats.uninvoiced_minutes, intlLocale, t('units.hour'))}`" class="entry-stat hinted">{{ formatHours(stats.uninvoiced_minutes, intlLocale, t('units.hour')) }}</span>
            <!-- only projects with a budget get a budget part -->
            <span v-if="stats && stats.budget_pct !== null" class="entry-stat budget" :class="budgetLevel(stats.budget_pct)" v-tip="`${t('entry.budget')}: ${stats.budget_pct}%`">
                <span class="budget-bar"><span class="budget-fill" :style="{ width: `${Math.min(100, Math.max(0, stats.budget_pct))}%` }"></span></span>{{ stats.budget_pct }}%
            </span>
        </span>
    </div>
</template>

<style scoped>
.entry-text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px; /* breathing room between the project line and the task/notes line */
}
.entry-client {
    color: var(--muted);
    font-size: 10px;
    line-height: 1.2;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
.entry-project {
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
.entry-project-line {
    display: flex;
    align-items: baseline;
    min-width: 0;
}
.entry-project-line > .entry-open {
    flex: none;
}
/* the code and the name wrap as one text, so a second line starts at the
   left edge, not under the name */
.entry-project-line > .entry-name {
    flex: 0 1 auto;
    min-width: 0;
}
.entry-code {
    color: var(--muted);
    font-weight: 500;
    font-variant-numeric: tabular-nums;
    margin-right: 2px;
}
.entry-text.editable {
    cursor: pointer;
}
.entry-text.editable:hover .entry-project {
    text-decoration: underline;
}
.entry-stats {
    display: flex;
    align-items: center;
    gap: 12px;
    color: var(--muted);
    font-size: 10px;
    line-height: 16px; /* whole pixels, so the bar and the numbers share one middle */
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    overflow: hidden;
    margin-top: 1px;
}
/* quiet until the row is pointed at: the list is about the work, not its totals */
.entry-stat {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    opacity: 0.5;
    transition: opacity 0.15s ease;
}
.entry:hover .entry-stat,
.last-timer:hover .entry-stat {
    opacity: 1;
}
/* a dotted line under a number says there are words behind it. Drawn as a
   border: WebKit ignores `text-decoration: underline dotted 1px` */
.entry-stat.hinted {
    position: relative;
}
.entry-stat.hinted::after {
    content: '';
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    border-bottom: 1px dotted currentColor;
}
.budget-bar {
    width: 36px;
    height: 4px;
    border-radius: 2px;
    background: color-mix(in srgb, currentColor 22%, transparent);
    overflow: hidden;
}
.budget-fill {
    display: block;
    height: 100%;
    border-radius: 2px;
    background: currentColor;
}
/* a budget that is running out is never quiet */
.entry-stat.budget.warn {
    color: #d97706; /* amber: from 60% of the budget */
    opacity: 1;
}
.entry-stat.budget.alarm {
    color: var(--danger); /* from 80% */
    opacity: 1;
}
/* "open in browser" at the end of the project name (board #445) */
.entry-open {
    display: inline-flex;
    align-items: center;
    /* the line is set on the baseline, where a drawing stands on its bottom
       edge: this brings its middle down to the middle of the capitals */
    position: relative;
    top: 1px;
    margin-left: 4px;
    padding: 1px;
    color: var(--muted);
    border-radius: 3px;
    opacity: 0.7;
}
.entry-open:hover,
.entry-open:focus-visible {
    color: var(--accent);
    opacity: 1;
}
.entry-open:focus-visible {
    outline: 1px solid var(--accent);
    outline-offset: 1px;
}
/* pointing at the icon is not pointing at the row's edit target */
.entry-text.editable:has(.entry-open:hover) .entry-project {
    text-decoration: none;
}
.entry-sub {
    color: var(--muted);
    font-size: 11px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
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
