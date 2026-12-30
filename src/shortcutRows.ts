// The shortcut rows: one recorder per action, drawn in the Settings window and
// on the popover's first-run card. Rust owns the registration (`set_shortcut`);
// this is the part both places share — which row is listening, which the
// system refused, and handing a binding over.

import { invoke } from '@tauri-apps/api/core';
import { ref, type Ref } from 'vue';
import type { Prefs } from './prefs.ts';
import { assignShortcut, SHORTCUT_ACTIONS, type ShortcutAction } from './shortcuts';

export const shortcutLabels: Record<ShortcutAction, string> = {
    toggleTimer: 'settings.shortcutToggleTimer',
    newTimer: 'settings.shortcutNewTimer',
    togglePopover: 'settings.shortcutTogglePopover',
    toggleInsights: 'settings.shortcutToggleInsights',
    showPresets: 'settings.shortcutShowPresets',
};

export function useShortcutRows(prefs: Ref<Prefs>) {
    /** The row being recorded right now, if any. */
    const recording = ref<ShortcutAction | null>(null);
    /** Rows whose combination the system refused, so the row can say so. */
    const shortcutTaken = ref<Partial<Record<ShortcutAction, boolean>>>({});
    /** Rows the desktop said no to after the fact (Wayland asks the person, in a dialog of its own). */
    const shortcutRefused = ref<Partial<Record<ShortcutAction, boolean>>>({});

    /** Hand one binding (or '' to unbind) to Rust. False when it was refused. */
    const applyShortcut = async (action: ShortcutAction, accel: string): Promise<boolean> => {
        let ok = false;
        try {
            await invoke('set_shortcut', { action, accelerator: accel || null });
            ok = true;
        } catch {
            /* the system refused the combination — or there is no Tauri to ask (plain-browser dev) */
        }
        shortcutTaken.value = { ...shortcutTaken.value, [action]: !ok };
        shortcutRefused.value = { ...shortcutRefused.value, [action]: false };
        return ok;
    };

    /**
     * Bind what was just recorded. A combination can only mean one thing, so the
     * row that held it gives it up first — both because that is the rule and
     * because the system would otherwise refuse the new binding as taken.
     */
    const setShortcut = async (action: ShortcutAction, accel: string) => {
        const next = assignShortcut(prefs.value.shortcuts, action, accel);
        const displaced = SHORTCUT_ACTIONS.filter((a) => a !== action && prefs.value.shortcuts[a] && !next[a]);
        for (const a of displaced) await applyShortcut(a, '');
        if (await applyShortcut(action, accel)) {
            prefs.value.shortcuts = next;
            return;
        }
        // refused: leave every row exactly as it was, including the displaced one
        for (const a of displaced) await applyShortcut(a, prefs.value.shortcuts[a]);
    };

    const clearShortcut = async (action: ShortcutAction) => {
        await applyShortcut(action, '');
        prefs.value.shortcuts = { ...prefs.value.shortcuts, [action]: '' };
        shortcutTaken.value = { ...shortcutTaken.value, [action]: false };
    };

    const startRecording = (action: ShortcutAction) => {
        recording.value = action;
        shortcutTaken.value = { ...shortcutTaken.value, [action]: false };
    };

    return { recording, shortcutTaken, shortcutRefused, applyShortcut, setShortcut, clearShortcut, startRecording };
}
