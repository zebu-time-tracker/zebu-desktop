<script setup lang="ts">
import { openUrl } from '@tauri-apps/plugin-opener';
import { useI18n } from 'vue-i18n';
import { budgetLevel, uninvoicedText, type ShownStats } from './entryStats';
import { vFullText } from './fullText';
import BudgetPie from './BudgetPie.vue';
import Icon from './Icon.vue';
import { intlLocale } from './i18n';
import { vTip } from './tip';

// What an entry is about: code and project, task - notes, client, totals. The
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
    stats?: ShownStats | null;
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
                <span class="entry-name clamp2"><span v-if="code" class="entry-code">{{ code }}</span>{{ project }}</span>
                <!-- opens the project in the browser, never the edit sheet -->
                <button v-if="projectUrl" class="entry-open" :title="t('entry.viewProject')" :aria-label="t('entry.viewProject')" @click.stop="openUrl(projectUrl)">
                    <svg viewBox="0 0 16 16" width="11" height="11" aria-hidden="true">
                        <path d="M9 2.5h4.5V7M13.5 2.5 7 9M11.5 9.5v3a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1h3" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
                    </svg>
                </button>
            </span>
            <span v-if="waiting" class="entry-waiting" :class="{ live: waitingNow }">⏳ {{ waiting }}</span>
        </span>
        <span v-if="task || notes" v-full-text="[task, notes].filter(Boolean).join(' - ')" class="entry-sub clamp2">{{ [task, notes].filter(Boolean).join(' - ') }}</span>
        <!-- one quiet line for what is about the project rather than the work -->
        <span v-if="client || ended" class="entry-about">
            <span v-if="client" v-full-text="client" class="entry-client">{{ client }}</span>
            <span v-if="ended" class="entry-stat">{{ ended }}</span>
        </span>
        <!-- where the project stands: its own line, so a long client moves nothing -->
        <span v-if="stats" class="entry-about entry-stats">
            <!-- a symbol and a number each; the words are in the tooltip -->
            <span v-if="stats.uninvoiced_minutes !== null || stats.uninvoiced_amount !== null" v-tip="`${t('entry.uninvoiced')}: ${uninvoicedText(stats, intlLocale, t('units.hour'))}`" class="entry-stat">
                <Icon name="stack" :size="10" />{{ uninvoicedText(stats, intlLocale, t('units.hour')) }}
            </span>
            <!-- only projects with a budget get a budget part -->
            <span v-if="stats.budget_pct !== null" class="entry-stat budget" :class="budgetLevel(stats.budget_pct)" v-tip="`${t('entry.budget')}: ${stats.budget_pct}%`">
                <BudgetPie :pct="stats.budget_pct" />{{ stats.budget_pct }}%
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
    gap: 1px;
}
.entry-client {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
}
.entry-project {
    font-size: 17px;
    line-height: 22px;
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
    display: inline-block;
    max-width: 100%;
    margin-right: 7px;
    padding: 1px 5px 0;
    border: 1px solid color-mix(in srgb, var(--muted) 75%, transparent);
    border-radius: 4px;
    color: var(--muted);
    font-size: 10px;
    font-weight: 400;
    line-height: 13px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    /* its middle on the middle of the capitals beside it */
    vertical-align: middle;
    position: relative;
    top: -1.5px;
}
.entry-text.editable {
    cursor: pointer;
}
.entry-text.editable:hover .entry-project {
    text-decoration: underline;
}
.entry-about {
    display: flex;
    align-items: center;
    gap: 12px;
    color: var(--muted);
    font-size: 12px;
    line-height: 16px;
    white-space: nowrap;
    overflow: hidden;
}
.entry-stats {
    margin-top: 6px;
    gap: 10px;
    font-size: 11px;
}
.entry-stat {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 5px;
}
.entry-stat.budget.warn {
    color: #d97706; /* amber: from 60% of the budget */
}
.entry-stat.budget.alarm {
    color: var(--danger); /* from 80% */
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
    opacity: 0; /* until the row is pointed at: at rest a row is only its words */
}
.entry-text:hover .entry-open {
    opacity: 0.7;
}
.entry-text .entry-open:hover,
.entry-text .entry-open:focus-visible {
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
/* Three styles make a row: the name, the work in the same ink, and the muted
   lines. Any more and the list reads as noise. */
.entry-sub {
    font-size: 12px;
    line-height: 16px;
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
