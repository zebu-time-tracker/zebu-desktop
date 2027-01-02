// The entry sheet's two rules worth testing on their own (board #398): what
// an edit's duration field asks the server for, and which keypress saves the
// sheet. The browser extension's src/entryForm.ts follows the same rules.
//
// Kept out of App.vue (like popover.ts and shortcuts.ts) so they are testable.

import { parseDuration } from './duration.ts';
import { takesTimeOn, type ProjectDates } from './projectDates.ts';

export interface EditDurationInput {
    /** What the duration field holds now. */
    typed: string;
    /** What it was prefilled with when the sheet opened. */
    opened: string;
    /** Whether the entry's clock is running. */
    running: boolean;
}

/** `minutes: null` leaves the entry's duration alone; `ok: false` refuses the save. */
export type DurationResult = { ok: true; minutes: number | null } | { ok: false };

export const editDurationToSave = ({ typed, opened, running }: EditDurationInput): DurationResult => {
    const value = typed.trim();
    const minutes = value ? parseDuration(value) : null;

    // A running timer's field shows its clock, not a duration to check: one
    // started seconds ago reads 0:00, and saving its notes must neither be
    // refused for that nor send it back (which would rebase the clock). Only a
    // duration the person typed is sent, and then 0 is a fair answer: the
    // server restarts the clock from zero.
    if (running) {
        if (!value || value === opened.trim()) return { ok: true, minutes: null };
        return minutes === null ? { ok: false } : { ok: true, minutes };
    }

    // A finished entry needs a real duration, and only a changed one is sent.
    if (value && (minutes === null || minutes <= 0)) return { ok: false };
    return { ok: true, minutes: value === opened.trim() ? null : minutes };
};

/** The keys of a keydown that the save shortcut reads. */
export type KeyPress = Pick<KeyboardEvent, 'key' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey' | 'isComposing'>;

/** Whether the platform string (navigator.platform and the like) is Apple's, where ⌘ is the command key. */
export const isApplePlatform = (platform: string): boolean => /mac|iphone|ipad|ipod/i.test(platform);

/**
 * ⌘↵ on a Mac, Ctrl+↵ elsewhere, saves the sheet from any of its fields. A
 * plain Enter is left alone, so the notes still take a newline, and so is an
 * Enter that confirms an input method's composition.
 */
export const isSaveShortcut = (e: KeyPress, apple: boolean): boolean =>
    e.key === 'Enter' && !e.isComposing && !e.altKey && (apple ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey);

/**
 * ⌘N on a Mac, Ctrl+N elsewhere, opens a new entry, as the footer's ＋ does
 * (board #449). Shift or Alt with it is some other shortcut, and so is ⌘N
 * held with Ctrl.
 */
export const isNewEntryShortcut = (e: KeyPress, apple: boolean): boolean =>
    e.key.toLowerCase() === 'n' && !e.isComposing && !e.altKey && !e.shiftKey && (apple ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey);

/** The keycap for the ＋ button's tooltip, e.g. "⌘N" or "Ctrl+N". */
export const newEntryShortcutHint = (apple: boolean, ctrl: string): string => (apple ? '⌘N' : `${ctrl}+N`);

/** The keycap shown in the save button; `ctrl` is the locale's name for the Control key. */
export const saveShortcutHint = (apple: boolean, ctrl: string): string => (apple ? '⌘↵' : `${ctrl}+↵`);

/**
 * The same two shortcuts as one keycap per key (board #517): ⌘ ↵ and ⌘ N on a
 * Mac, the locale's Ctrl name with ↵ or N elsewhere.
 */
export const saveShortcutKeys = (apple: boolean, ctrl: string): string[] => [apple ? '⌘' : ctrl, '↵'];
export const newEntryShortcutKeys = (apple: boolean, ctrl: string): string[] => [apple ? '⌘' : ctrl, 'N'];

/**
 * The task to keep when the project changes (board #501): the same one if the
 * new project has it, else none — a task belongs to its project, and one left
 * over from the last project would be saved against the wrong one.
 */
export const taskForProject = (tasks: readonly { id: string }[], taskId: string): string => (taskId && tasks.some((t) => t.id === taskId) ? taskId : '');

/**
 * What a new timer starts from: the last timer's project and task, so ＋ is a
 * copy of the work just done (board #522). The task only when that project
 * still has it; a project that is gone, or takes no time on `date`, falls back
 * to the first on the list that does.
 */
export const newTimerPrefill = (
    projects: readonly (ProjectDates & { id: string; tasks?: readonly { id: string }[] })[],
    last: { project_id: string; task_id: string | null } | null,
    date = '',
): { project_id: string; task_id: string } => {
    const open = projects.filter((p) => takesTimeOn(p, date));
    const project = last ? open.find((p) => p.id === last.project_id) : undefined;
    if (project) return { project_id: project.id, task_id: taskForProject(project.tasks ?? [], last?.task_id ?? '') };
    return { project_id: open[0]?.id ?? '', task_id: '' };
};

/** What the sheet holds when a task has just been chosen. */
export interface SheetState {
    /** Whether an existing entry is being edited. */
    editing: boolean;
    /** Whether the sheet's date is today: a timer can only start today. */
    today: boolean;
    /** What the duration field holds. */
    duration: string;
}

/** Whether saving the sheet starts a timer, rather than logging a block or changing an entry. */
export const startsTimer = ({ editing, today, duration }: SheetState): boolean => !editing && today && !duration.trim();

/**
 * Where Return in the task search goes. A new timer needs no date or duration,
 * so it goes to the notes; a block on another day still lacks its duration.
 * Tab is not asked: it goes to the next field on the sheet, the date.
 */
export const fieldAfterTask = (sheet: SheetState): 'date' | 'duration' | 'notes' => {
    if (sheet.editing) return 'date';
    return !sheet.today && !sheet.duration.trim() ? 'duration' : 'notes';
};

/**
 * A plain Return in notes that are still empty starts the timer, so a timer is
 * project, Return, task, Return, Return. Once something is typed, Return is a
 * newline again. A held key does not count: it is the Return that chose the task.
 */
export const isStartKey = (e: KeyPress & Partial<Pick<KeyboardEvent, 'shiftKey' | 'repeat'>>, notes: string, sheet: SheetState): boolean =>
    e.key === 'Enter' && !e.isComposing && !e.repeat && !e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey && notes === '' && startsTimer(sheet);

/** A field of the sheet, as clicked on its row in the list. */
export type EntryField = 'project' | 'task' | 'notes' | 'duration';
