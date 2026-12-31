// The preferences, as they are kept in localStorage. Two windows hold a copy
// (board #627): the popover, which is always there and is the one that tells
// Rust about them, and the Settings window, which is where they are changed.
// Each writes the whole object and reads it again when the other has written;
// `mergePrefs` is what keeps that from going round in a circle.

import { DEFAULT_EXCLUDED } from './focus.ts';
import { noShortcuts, readShortcuts, type Shortcuts } from './shortcuts.ts';

export const PREFS_KEY = 'zebu.prefs';

export interface Prefs {
    appearance: 'system' | 'dark' | 'light';
    dock: boolean;
    hideOnBlur: boolean;
    idleEnabled: boolean;
    idleMinutes: number;
    /** The project's code before its name, on rows and in the calendar. */
    showCodes: boolean;
    /** The hours not invoiced yet, under a row's project. */
    showUninvoiced: boolean;
    /** What those hours are worth, beside them. Off until turned on. */
    showAmounts: boolean;
    /** How much of the project's budget is used, under a row's project. */
    showBudgets: boolean;
    language: string; // 'system' or a locale code from SUPPORTED_LOCALES
    shortcuts: Shortcuts; // system-wide hotkeys, one accelerator per action ('' = unbound)
    /** Which first-run offer of hotkeys this install has answered; 0 before any (src/shortcuts.ts). */
    shortcutDefaults: number;
    /** Focus tracking (board #401): off until the user turns it on. Rust samples nothing while false. */
    focusEnabled: boolean;
    /** Apps never recorded, one per line — the password managers by default. */
    focusExclude: string;
    /** Seconds a window needs in front before it is logged (board #445). */
    focusMinSeconds: number;
}

export const defaultPrefs = (): Prefs => ({
    appearance: 'system',
    dock: false,
    hideOnBlur: true,
    idleEnabled: true,
    idleMinutes: 10,
    showCodes: true,
    showUninvoiced: true,
    showAmounts: false,
    showBudgets: true,
    language: 'system',
    shortcuts: noShortcuts(),
    shortcutDefaults: 0,
    focusEnabled: false,
    focusExclude: DEFAULT_EXCLUDED.join('\n'),
    focusMinSeconds: 30,
});

/** What is stored, over the defaults. Anything unreadable is a fresh install. */
export const readPrefs = (raw: string | null): Prefs => {
    const prefs = defaultPrefs();
    try {
        const stored: unknown = JSON.parse(raw ?? '{}');
        if (stored && typeof stored === 'object') Object.assign(prefs, stored);
    } catch {
        /* fresh defaults */
    }
    // the assign above is shallow, so an older build's prefs (or a hand-edited
    // file) could leave a row without an accelerator to render
    prefs.shortcuts = readShortcuts(prefs.shortcuts);
    return prefs;
};

/**
 * Take what the other window stored. Only the keys whose value differs are
 * assigned, and the answer is whether any did: a copy that already agrees is
 * left untouched, so it is not written back and the other window is not told
 * about its own change.
 */
export const mergePrefs = (current: Prefs, stored: Prefs): boolean => {
    let changed = false;
    const into = current as unknown as Record<string, unknown>;
    for (const [key, value] of Object.entries(stored)) {
        if (JSON.stringify(into[key]) === JSON.stringify(value)) continue;
        into[key] = value;
        changed = true;
    }
    return changed;
};
