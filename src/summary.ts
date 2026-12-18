// The Insights figures with the running timer added on top, so the tiles and
// charts count up with the clock instead of waiting for a stop. Pure,
// unit-tested (tests/summary.test.ts); the extension's src/summary.ts does
// the same arithmetic.
import type { Summary } from './api';

const pad = (n: number) => String(n).padStart(2, '0');

/** Monday of the week holding `date` ("YYYY-MM-DD"), as the server counts weeks. */
export function mondayOf(date: string): string {
    const d = new Date(`${date}T00:00:00`);
    d.setDate(d.getDate() - ((d.getDay() + 6) % 7));
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/**
 * `summary` plus `extra`: the minutes the running timer has accrued beyond
 * its stored minutes, added to every total the timer belongs to. `today` is
 * the local date.
 *
 * The figures must be the banked ones (GET /api/summary?banked=1). A summary
 * marked `live_included` holds the running time already and is left as it is:
 * adding it again showed the running timer twice.
 */
export function liveSummary(summary: Summary, running: { date: string; is_billable: boolean } | null, extra: number, today: string): Summary {
    if (!running || !extra || summary.live_included) return summary;
    const [ry, rm, rd] = running.date.split('-').map(Number);
    const [ty, tm] = today.split('-').map(Number);
    const live: Summary = { ...summary, month_by_day: [...summary.month_by_day], year_by_month: [...summary.year_by_month] };
    if (running.date === today) live.today += extra;
    if (mondayOf(running.date) === mondayOf(today)) live.this_week += extra;
    if (ry === ty && rm === tm) {
        live.this_month += extra;
        if (running.is_billable) live.uninvoiced_minutes += extra;
        if (rd - 1 < live.month_by_day.length) live.month_by_day[rd - 1] += extra;
    }
    if (ry === ty && rm - 1 < live.year_by_month.length) live.year_by_month[rm - 1] += extra;
    return live;
}
