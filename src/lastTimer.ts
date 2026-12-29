// The card above the list: the running timer, or the last managed one.
import type { ProjectOption } from './api';

/** The project's client from the timesheet's projects, if the project is there and has one. */
export const clientOf = (projects: ProjectOption[] | undefined, projectId: string): string | null =>
    projects?.find((p) => p.id === projectId)?.client ?? null;

/**
 * What the card above the list does about a timer that is also in the day on
 * show. The card stands for the row, which leaves the list, so nothing is
 * there twice (board #450). A locked one keeps its row, and has no card.
 */
export const cardFor = <E extends { id: string; locked: boolean }>(entryId: string | undefined, dayEntries: E[], weekLocked: boolean): { row: E | null; card: boolean } => {
    const row = dayEntries.find((e) => e.id === entryId) ?? null;
    if (!row) return { row: null, card: true };
    return row.locked || weekLocked ? { row: null, card: false } : { row, card: true };
};

const dayNumber = (date: string): number => {
    const [y, m, d] = date.split('-').map(Number);
    return Date.UTC(y, m - 1, d) / 86_400_000;
};

/**
 * How long ago `date` was, as the app's locale says it: "yesterday",
 * "3 days ago", "2 weeks ago", "last month". Both dates are YYYY-MM-DD, so
 * this counts calendar days, not 24-hour spans.
 */
export const relativeDay = (date: string, today: string, locale: string): string => {
    const rtf = new Intl.RelativeTimeFormat(locale, { numeric: 'auto' });
    const days = Math.max(0, Math.round(dayNumber(today) - dayNumber(date)));
    if (days < 7) return rtf.format(-days, 'day');
    if (days < 30) return rtf.format(-Math.floor(days / 7), 'week');
    const [ty, tm, td] = today.split('-').map(Number);
    const [y, m, d] = date.split('-').map(Number);
    const months = Math.max(1, (ty - y) * 12 + (tm - m) - (td < d ? 1 : 0));
    if (months < 12) return rtf.format(-months, 'month');
    return rtf.format(-Math.floor(months / 12), 'year');
};
