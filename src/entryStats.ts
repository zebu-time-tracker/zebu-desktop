// The meta line under a timer row (board #420): "View project · Uninvoiced:
// 32h · Budget: 65%". Kept out of App.vue so the rules are testable.

/** Budget burn from 60% is a warning, from 80% an alarm. */
export type BudgetLevel = 'ok' | 'warn' | 'alarm';

export const BUDGET_WARN_PCT = 60;
export const BUDGET_ALARM_PCT = 80;

export const budgetLevel = (pct: number): BudgetLevel => (pct >= BUDGET_ALARM_PCT ? 'alarm' : pct >= BUDGET_WARN_PCT ? 'warn' : 'ok');

/**
 * Minutes as a plain hour count: one decimal under ten hours ("3.5h"), whole
 * hours from ten ("32h"), "0h" for none and "0.1h" for a few minutes. Never days or minutes, so the number
 * reads the same way whatever its size. `unit` is the locale's hour suffix.
 */
export const formatHours = (minutes: number, locale: string, unit = 'h'): string => {
    // a few minutes are still something: never round them away to "0h"
    const hours = minutes > 0 ? Math.max(minutes / 60, 0.1) : 0;
    const digits = hours < 10 ? 1 : 0;
    const n = new Intl.NumberFormat(locale, { maximumFractionDigits: digits, minimumFractionDigits: 0 }).format(hours);
    return `${n}${unit}`;
};

/** An amount in whole units of its own currency: what is left to bill at a glance, not an invoice. */
export const formatAmount = (minor: number, currency: string, locale: string): string =>
    new Intl.NumberFormat(locale, { style: 'currency', currency, maximumFractionDigits: 0, minimumFractionDigits: 0 }).format(minor / 100);

/** The server's totals of a project; it leaves out what a person may not see, and an older one the amount. */
interface Totals {
    total_minutes: number;
    uninvoiced_minutes?: number;
    uninvoiced_amount?: number | null;
    running_rate_amount?: number | null;
}

/** The totals with the minutes the timer has run since the server banked them. */
export const withRunning = <T extends Totals>(stats: T, extra: number, billable: boolean): T => ({
    ...stats,
    total_minutes: stats.total_minutes + extra,
    ...(stats.uninvoiced_minutes == null ? {} : { uninvoiced_minutes: stats.uninvoiced_minutes + (billable ? extra : 0) }),
    ...(stats.uninvoiced_amount == null ? {} : { uninvoiced_amount: stats.uninvoiced_amount + Math.round((extra * (stats.running_rate_amount ?? 0)) / 60) }),
});

/** What a row draws of its project's totals, null where it draws nothing. */
export interface ShownStats {
    uninvoiced_minutes: number | null;
    uninvoiced_amount: number | null;
    currency: string;
    budget_pct: number | null;
}

/**
 * The totals left once Settings has had its say; the server leaves out what
 * a person may not see. Null when no part is
 * left, so the row drops the whole line rather than keeping an empty one.
 */
export const shownStats = (
    stats: { uninvoiced_minutes?: number; uninvoiced_amount?: number | null; currency?: string; budget_pct?: number | null } | null,
    show: { showUninvoiced: boolean; showAmounts: boolean; showBudgets: boolean },
): ShownStats | null => {
    const uninvoiced_minutes = (show.showUninvoiced ? stats?.uninvoiced_minutes : null) ?? null;
    const amount = (show.showAmounts && stats?.currency ? stats.uninvoiced_amount : null) ?? 0;
    const uninvoiced_amount = amount >= 50 ? amount : null; // under half a unit it would read "0"
    const budget_pct = (show.showBudgets ? stats?.budget_pct : null) ?? null;
    if (uninvoiced_minutes === null && uninvoiced_amount === null && budget_pct === null) return null;
    return { uninvoiced_minutes, uninvoiced_amount, currency: stats?.currency ?? '', budget_pct };
};

/** "13h · €1,172", or the one of the two that is shown; '' for neither. */
export const uninvoicedText = (stats: ShownStats, locale: string, unit = 'h'): string =>
    [
        stats.uninvoiced_minutes === null ? '' : formatHours(stats.uninvoiced_minutes, locale, unit),
        stats.uninvoiced_amount === null ? '' : formatAmount(stats.uninvoiced_amount, stats.currency, locale),
    ]
        .filter(Boolean)
        .join('\u00a0\u2009·\u00a0\u2009');
