<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { api, formatMinutes, type Entry } from './api';
import { addDays, addMonths, heat, monthGrid, weekStartOf } from './calendar';
import { dayLabel } from './dayLabel';
import Icon from './Icon.vue';
import { intlLocale } from './i18n';

// A month as a heat map: the more hours, the greener the day. Pointing at a
// day says how many and on what. The totals are one request a month. A day's entries come with its week,
// fetched when the day is first pointed at.
const props = defineProps<{
    selected: string;
    today: string;
    /** The week the popover already has, with a running timer's time in it. */
    weekStart: string;
    weekEntries: Entry[];
    elapsed: (entry: Entry) => number;
    codeOf: (projectId: string) => string | null | undefined;
}>();
const emit = defineEmits<{ pick: [date: string]; resized: [] }>();
const { t } = useI18n();

const month = ref(props.selected.slice(0, 7));
const cells = computed(() => monthGrid(month.value));
const title = computed(() => new Intl.DateTimeFormat(intlLocale.value, { month: 'long', year: 'numeric' }).format(new Date(`${month.value}-01T00:00:00`)));
const letters = computed(() => {
    const f = new Intl.DateTimeFormat(intlLocale.value, { weekday: 'narrow' });
    return Array.from({ length: 7 }, (_, i) => f.format(new Date(2024, 0, 1 + i))); // a Monday
});

const totals = ref<Record<string, number>>({});
const failed = ref('');
let asked = 0;
const load = async () => {
    const mine = ++asked;
    try {
        const { days } = await api.report(`${month.value}-01`, addDays(`${addMonths(month.value, 1)}-01`, -1));
        if (mine !== asked) return;
        totals.value = { ...days };
        failed.value = '';
    } catch (e: any) {
        if (mine === asked) failed.value = e.message === 'unauthenticated' ? '' : e.message;
    }
};

const inHand = (date: string) => weekStartOf(date) === props.weekStart;
const sum = (entries: Entry[]) => entries.reduce((s, e) => s + props.elapsed(e), 0);
/** The popover's own week is counted from its entries, so a running timer ticks here too. */
const minutesOn = (date: string) => (inHand(date) ? sum(props.weekEntries.filter((e) => e.date === date)) : (totals.value[date] ?? 0));

// ---- the day pointed at ----------------------------------------------------

const shown = ref<string | null>(null);
const weeks = ref<Record<string, Entry[]>>({});
const pending = new Set<string>();
const entriesOn = computed<Entry[] | null>(() => {
    if (!shown.value) return null;
    const from = inHand(shown.value) ? props.weekEntries : weeks.value[weekStartOf(shown.value)];
    return from?.filter((e) => e.date === shown.value) ?? null;
});
const MOST = 5;

let settle: ReturnType<typeof setTimeout> | undefined;
// the total is watched too: a day pointed at before the month has arrived is
// only known to hold something once it does
watch([shown, () => !!shown.value && minutesOn(shown.value) > 0], ([date, any]) => {
    clearTimeout(settle);
    if (!date || !any || inHand(date)) return;
    const week = weekStartOf(date);
    if (weeks.value[week] || pending.has(week)) return;
    // a pointer crossing the month is not asking about every week it passes
    settle = setTimeout(async () => {
        pending.add(week);
        try {
            const { entries } = await api.timesheet(date);
            weeks.value = { ...weeks.value, [week]: entries };
        } catch {
            /* the day's total still stands; pointing at it again asks again */
        } finally {
            pending.delete(week);
        }
    }, 60);
});

// ---- moving about ----------------------------------------------------------

const root = ref<HTMLElement | null>(null);
const focusDay = (date: string) => root.value?.querySelector<HTMLElement>(`[data-day="${date}"]`)?.focus();
const go = (months: number) => {
    month.value = addMonths(month.value, months);
    shown.value = null;
};
const STEPS: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7 };
const onKey = async (e: KeyboardEvent, date: string) => {
    if (!(e.key in STEPS)) return;
    e.preventDefault();
    const to = addDays(date, STEPS[e.key]);
    if (!to.startsWith(month.value)) month.value = to.slice(0, 7);
    await nextTick();
    focusDay(to);
};
/** One day of the grid is a Tab stop; the arrows reach the rest. */
const tabStop = computed(() => shown.value ?? (props.selected.startsWith(month.value) ? props.selected : `${month.value}-01`));

watch(month, () => {
    totals.value = {};
    void load();
    void nextTick(() => emit('resized'));
});
onMounted(() => {
    void load();
    focusDay(props.selected);
    shown.value = null; // the keyboard's place, not a day asked about
    emit('resized');
});
</script>

<template>
    <div ref="root" class="calendar" role="dialog" :aria-label="t('calendar.title')">
        <div class="cal-month">
            <div class="cal-nav">
                <button :title="t('calendar.previousMonth')" :aria-label="t('calendar.previousMonth')" @click="go(-1)"><Icon name="chevronLeft" :size="11" /></button>
                <span class="cal-title" aria-live="polite">{{ title }}</span>
                <button :title="t('calendar.nextMonth')" :aria-label="t('calendar.nextMonth')" @click="go(1)"><Icon name="chevronRight" :size="11" /></button>
            </div>
            <div class="cal-grid" @mouseleave="shown = null">
                <span v-for="(letter, i) in letters" :key="`l${i}`" class="cal-letter" aria-hidden="true">{{ letter }}</span>
                <template v-for="(date, i) in cells" :key="date ?? `b${i}`">
                    <span v-if="!date"></span>
                    <button
                        v-else
                        class="cal-day"
                        :class="[`heat-${heat(minutesOn(date))}`, { today: date === today }]"
                        :data-day="date"
                        :tabindex="date === tabStop ? 0 : -1"
                        :aria-label="`${dayLabel(date, intlLocale)}, ${minutesOn(date) ? formatMinutes(minutesOn(date)) : t('calendar.noTime')}`"
                        :aria-current="date === today ? 'date' : undefined"
                        @mouseenter="shown = date"
                        @focus="shown = date"
                        @keydown="onKey($event, date)"
                        @click="emit('pick', date)"
                    >
                        <span class="cal-number">{{ Number(date.slice(8)) }}</span>
                    </button>
                </template>
            </div>
            <p v-if="failed" class="error cal-error">{{ failed }}</p>
        </div>
        <div v-if="shown" class="cal-detail">
            <p class="cal-head">
                <span>{{ dayLabel(shown, intlLocale) }}</span>
                <span v-if="minutesOn(shown)">{{ formatMinutes(minutesOn(shown)) }}</span>
            </p>
            <p v-if="!minutesOn(shown) && !entriesOn?.length" class="muted cal-none">{{ t('calendar.noTime') }}</p>
            <template v-else-if="entriesOn">
                <div v-for="entry in entriesOn.slice(0, MOST)" :key="entry.id" class="cal-item">
                    <span class="cal-item-name"><span v-if="codeOf(entry.project_id)" class="cal-code">[{{ codeOf(entry.project_id) }}] </span>{{ entry.project }}</span>
                    <span class="cal-item-sub">{{ [entry.task, entry.notes].filter(Boolean).join(' — ') }}</span>
                    <span class="cal-item-time">{{ formatMinutes(elapsed(entry)) }}</span>
                </div>
                <p v-if="entriesOn.length > MOST" class="muted cal-none">+{{ entriesOn.length - MOST }}</p>
            </template>
        </div>
    </div>
</template>

<style scoped>
.calendar {
    position: relative;
    padding: 12px;
}
.cal-month {
    width: 235px; /* seven whole-pixel squares and their gaps */
}
.cal-nav {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 6px;
}
.cal-nav button {
    display: flex;
    padding: 6px;
    border-radius: 6px;
    color: var(--muted);
}
.cal-nav button:hover {
    color: var(--text);
    background: var(--accent-soft);
}
.cal-title {
    font-weight: 600;
}
.cal-title::first-letter {
    text-transform: uppercase;
}
.cal-grid {
    display: grid;
    grid-template-columns: repeat(7, 1fr);
    gap: 3px;
}
.cal-letter {
    text-align: center;
    color: var(--muted);
    font-size: 11px;
    padding-bottom: 2px;
}
.cal-day {
    display: flex;
    align-items: center;
    justify-content: center;
    height: 28px;
    padding: 0;
    border-radius: 7px;
    font-variant-numeric: tabular-nums;
}
.cal-number {
    font-size: 11px;
    line-height: 14px;
    /* digits sit a little under the middle of their line */
    position: relative;
    top: -0.5px;
    color: var(--muted);
}
/* the more hours, the greener: a month's shape before any number is read */
.heat-1 { background: color-mix(in srgb, var(--accent) 16%, transparent); }
.heat-2 { background: color-mix(in srgb, var(--accent) 32%, transparent); }
.heat-3 { background: color-mix(in srgb, var(--accent) 52%, transparent); }
.heat-4 { background: color-mix(in srgb, var(--accent) 75%, transparent); }
.cal-day:not(.heat-0) .cal-number {
    color: var(--text);
}
.heat-0 {
    background: color-mix(in srgb, var(--text) 5%, transparent);
}
.cal-day.today .cal-number {
    color: var(--text);
    font-weight: 700;
}
/* today: a green ring standing clear of its square, whatever the square's own green */
.cal-day.today {
    box-shadow:
        inset 0 0 0 2px var(--accent),
        inset 0 0 0 4px var(--bg-raised);
}
/* pointed at: the square only darkens a little */
.cal-day:hover:not(.today),
.cal-day:focus-visible:not(.today) {
    box-shadow: inset 0 0 0 2px color-mix(in srgb, var(--text) 22%, transparent);
}
.cal-day:focus-visible {
    outline: none;
}
.cal-error {
    padding: 8px 0 0;
}
/* the day pointed at, beside the month: nothing in the month moves for it */
.cal-detail {
    position: absolute;
    top: -1px;
    right: calc(100% + 7px);
    width: 191px;
    padding: 8px 12px 10px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--bg-raised);
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.35);
    font-size: 12px;
    pointer-events: none;
}
.cal-head {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    font-weight: 600;
    line-height: 23px;
    margin-bottom: 6px;
    font-variant-numeric: tabular-nums;
}
.cal-item {
    display: grid;
    grid-template-columns: 1fr auto;
    column-gap: 8px;
    padding: 4px 0;
    line-height: 15px;
}
.cal-item-name {
    grid-column: 1 / -1;
}
.cal-item-name,
.cal-item-sub {
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
.cal-item-sub,
.cal-code {
    color: var(--muted);
}
.cal-item-sub {
    font-size: 11px;
}
.cal-item-time {
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
}
.cal-none {
    font-size: 11px;
}
</style>
