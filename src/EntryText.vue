<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { openUrl } from '@tauri-apps/plugin-opener';
import { useI18n } from 'vue-i18n';
import { budgetLevel, uninvoicedText, type ShownStats } from './entryStats';
import { vFullText } from './fullText';
import BudgetPie from './BudgetPie.vue';
import Icon from './Icon.vue';
import MiddleTruncate from './MiddleTruncate.vue';
import { intlLocale } from './i18n';
import type { EntryField } from './entryForm';
import { vTip } from './tip';
import { noWidow, noWidowWork } from './widow';

// What an entry is about: project, task - notes, client, code and totals. The
// same on a row of the list and on the card above it, which stands for a row.
const props = defineProps<{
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
    /** A click anywhere but the link edits it, starting at the field that was clicked. */
    editable?: boolean;
    /** The project in the browser; no link without one. */
    projectUrl?: string | null;
}>();
const emit = defineEmits<{ edit: [field?: EntryField] }>();
const { t } = useI18n();
const work = computed(() => noWidowWork(props.task, props.notes));

// The link stands right after the first line of the name, however the rest of
// it wraps. A wrapped name's box is as wide as the row, so only its text says
// where that is: read when the row is pointed at, as the link is seen then.
const el = ref<HTMLElement | null>(null);
const nameEl = ref<HTMLElement | null>(null);
const linkLeft = ref(0);
const placeLink = () => {
    if (!el.value || !nameEl.value) return;
    const firstLine = nameEl.value.getClientRects()[0];
    if (firstLine) linkLeft.value = firstLine.right - el.value.getBoundingClientRect().left;
};
let row: Element | null = null;
onMounted(() => {
    row = el.value?.closest('.entry') ?? null;
    row?.addEventListener('mouseenter', placeLink);
    placeLink(); // a row can appear under the pointer
});
onUnmounted(() => row?.removeEventListener('mouseenter', placeLink));
</script>

<template>
    <div ref="el" class="entry-text" :class="{ editable }" :title="editable ? t('entry.edit') : undefined" @click="editable && emit('edit')">
        <span v-full-text="project ?? ''" class="entry-project">
            <!-- two lines at most, then "…" (issue 531) -->
            <span class="entry-name clamp2"><span ref="nameEl" class="entry-field" @click.stop="editable && emit('edit', 'project')">{{ noWidow(project ?? '') }}</span></span>
            <span v-if="waiting" class="entry-waiting" :class="{ live: waitingNow }">⏳ {{ waiting }}</span>
        </span>
        <!-- opens the project in the browser, never the edit sheet -->
        <button v-if="projectUrl" v-tip="t('entry.viewProject')" class="entry-open" :style="{ left: `${linkLeft}px` }" :aria-label="t('entry.viewProject')" @focus="placeLink" @click.stop="openUrl(projectUrl)">
            <svg viewBox="0 0 16 16" width="11" height="11" aria-hidden="true">
                <path d="M9 2.5h4.5V7M13.5 2.5 7 9M11.5 9.5v3a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1h3" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
            </svg>
        </button>
        <span v-if="task || notes" v-full-text="[task, notes].filter(Boolean).join(' - ')" class="entry-sub clamp2"><span v-if="task" class="entry-field" @click.stop="editable && emit('edit', 'task')">{{ work.task }}</span>{{ work.dash }}<span v-if="notes" class="entry-field" @click.stop="editable && emit('edit', 'notes')">{{ work.notes }}</span></span>
        <!-- one quiet line for what is about the project rather than the work -->
        <span v-if="client || ended" class="entry-about">
            <span v-if="client" v-full-text="client" class="entry-client entry-field" @click.stop="editable && emit('edit', 'project')">{{ client }}</span>
            <span v-if="ended" class="entry-stat">{{ ended }}</span>
        </span>
        <!-- the project's code and where it stands: its own line, so a long client moves nothing -->
        <span v-if="code || stats" class="entry-about entry-stats">
            <span v-if="code" v-full-text="code" class="entry-code"><MiddleTruncate :text="code" :tail="9" /></span>
            <!-- a symbol and a number each; the words are in the tooltip -->
            <span v-if="stats && (stats.uninvoiced_minutes !== null || stats.uninvoiced_amount !== null)" v-tip="`${t('entry.uninvoiced')}: ${uninvoicedText(stats, intlLocale, t('units.hour'))}`" class="entry-stat">
                <Icon name="stack" :size="10" />{{ uninvoicedText(stats, intlLocale, t('units.hour')) }}
            </span>
            <!-- only projects with a budget get a budget part -->
            <span v-if="stats && stats.budget_pct !== null" class="entry-stat budget" :class="budgetLevel(stats.budget_pct)" v-tip="`${t('entry.budget')}: ${stats.budget_pct}%`">
                <BudgetPie :pct="stats.budget_pct" />{{ stats.budget_pct }}%
            </span>
        </span>
    </div>
</template>

<style scoped>
.entry-text {
    position: relative;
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
.entry-code {
    flex: 0 1 auto;
    min-width: 0;
    max-width: 130px; /* a long one loses its middle, and is whole on hover */
    padding: 0 5px;
    border: 1px solid color-mix(in srgb, var(--muted) 75%, transparent);
    border-radius: 4px;
    line-height: 14px; /* in the row's own size, its capitals are in the middle of the box */
    overflow: hidden;
}
.entry-text.editable {
    cursor: pointer;
}
/* only what is pointed at: that is the field a click starts in */
.entry-text.editable .entry-field:hover {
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
/* "open in browser", after the first line of the name (board #445) */
.entry-open {
    position: absolute;
    top: 2.5px; /* its middle is that of the line's capitals */
    margin-left: 2px;
    display: flex;
    padding: 3px;
    color: var(--muted);
    border-radius: 4px;
    opacity: 0; /* until the row is pointed at: at rest a row is only its words */
}
.entry:hover .entry-open {
    opacity: 0.7;
}
.entry .entry-open:hover,
.entry .entry-open:focus-visible {
    color: var(--accent);
    opacity: 1;
}
.entry-open:focus-visible {
    outline: 1px solid var(--accent);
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
