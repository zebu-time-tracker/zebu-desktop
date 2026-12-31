// The card that offers an earlier day's timer while today is empty.
import type { ProjectOption } from './api';

/** The project's client from the timesheet's projects, if the project is there and has one. */
export const clientOf = (projects: ProjectOption[] | undefined, projectId: string): string | null =>
    projects?.find((p) => p.id === projectId)?.client ?? null;

/**
 * Whether the day on show offers the last timer: today, with nothing in it
 * yet. A day with rows has a ▶ on each, and a timer dated today without a row
 * is one that was deleted.
 */
export const offersLastTimer = (lastDate: string | undefined, shown: string, today: string, rows: number): boolean =>
    !!lastDate && lastDate !== today && shown === today && rows === 0;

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
