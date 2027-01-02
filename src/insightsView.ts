// What the Insights window shows: the popover's header has a button for each,
// and the window reads the choice whenever it is shown. Kept in localStorage,
// which the two windows share, so a window that is still being created has it.

export type InsightsView = 'summary' | 'focus';

const KEY = 'zebu.insightsView';

export const readInsightsView = (focusEnabled: boolean): InsightsView => {
    try {
        return focusEnabled && localStorage.getItem(KEY) === 'focus' ? 'focus' : 'summary';
    } catch {
        return 'summary';
    }
};

export const storeInsightsView = (view: InsightsView) => {
    try {
        localStorage.setItem(KEY, view);
    } catch {
        /* the window shows the summary */
    }
};
