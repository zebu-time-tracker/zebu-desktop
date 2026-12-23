// Global (system-wide) hotkeys: turning a keypress into an accelerator string,
// and an accelerator back into the symbols macOS writes it with.
//
// The stored form is a Tauri accelerator — "Control+Alt+Shift+Super+KeyS" —
// which is what Rust hands to the global-shortcut plugin. The key half is the
// KeyboardEvent's `code`, the *physical* key, so a binding stays on the same
// key whatever the layout prints on it; global-hotkey's parser takes those W3C
// names verbatim (see KEY_CODE / NAMED_KEYS, which mirror what it accepts —
// anything outside them would be refused at registration, so a recorder that
// only ever produces these can't store a binding the shell will reject).
//
// Kept out of App.vue (like idle.ts) because the mapping is fiddly enough to be
// worth testing on its own.

/** The things a hotkey can do. Rust matches on these names. */
export type ShortcutAction = 'toggleTimer' | 'newTimer' | 'togglePopover' | 'toggleInsights' | 'showPresets';

/** Row order in the settings popover, and the order they are registered in. */
export const SHORTCUT_ACTIONS: ShortcutAction[] = ['toggleTimer', 'newTimer', 'togglePopover', 'toggleInsights', 'showPresets'];

/** One accelerator per action; '' is "not bound". */
export type Shortcuts = Record<ShortcutAction, string>;

/** Every action unbound. Built from the catalogue so the two can't drift apart. */
export const noShortcuts = (): Shortcuts => Object.fromEntries(SHORTCUT_ACTIONS.map((action) => [action, ''])) as Shortcuts;

/**
 * Whatever came out of localStorage, made safe to render: unknown actions are
 * dropped and missing ones default to unbound, so a catalogue of actions that
 * grows (or an older build's prefs) can never leave a row undefined.
 */
export const readShortcuts = (stored: unknown): Shortcuts => {
    const shortcuts = noShortcuts();
    if (!stored || typeof stored !== 'object') return shortcuts;
    for (const action of SHORTCUT_ACTIONS) {
        const value = (stored as Record<string, unknown>)[action];
        if (typeof value === 'string') shortcuts[action] = value;
    }
    return shortcuts;
};

// ---- the bindings a Mac is offered ------------------------------------------
//
// A hotkey nobody has recorded is a hotkey nobody uses: the five rows shipped
// empty, behind Settings › Keyboard shortcuts, so starting or stopping a timer
// from the keyboard took finding that tab first (board #569). The three that
// are the timer itself are now offered, once, on a card the first time the
// popover opens (App.vue: `shortcutOffer`); nothing is bound until the person
// says so there, and any row can be changed or emptied first.
//
// The keys are Harvest for Mac's, since that is where many people's hands
// already are: ⌥⌘N starts a new timer and ⌥⌘T shows and hides the timesheet.
// Harvest has no key for start/stop (it is a click on the menubar icon), so
// that one is ours: ⌥⌘P, the pill being a play/pause button. Harvest's other
// two, ⌥⌘S for the summary and ⌥⌘F for favourites, are not offered: Insights
// and presets are not the timer, and those combinations are Save All and
// Replace in an editor. Their rows stay empty for whoever wants them.
//
// Windows and Linux get the same letters on Ctrl+Alt+Shift (board #574).
// Harvest for Windows uses Ctrl+Alt alone, which is AltGr: with N it is how
// Polish types ń. With Shift as well, what is left is the capital Ń. The Windows
// key is the system's own on both, and Ctrl+Alt+T is Ubuntu's terminal.

/**
 * Bumped when the offer changes, so a new one reaches people who answered the
 * old. By platform: Windows and Linux "answered" version 1 by having nothing
 * to be offered, and a Mac's answer to it still stands.
 */
export const shortcutDefaultsVersion = (apple: boolean): number => (apple ? 1 : 2);

export const defaultShortcuts = (apple: boolean): Partial<Shortcuts> =>
    apple
        ? { toggleTimer: 'Alt+Super+KeyP', newTimer: 'Alt+Super+KeyN', togglePopover: 'Alt+Super+KeyT' }
        : { toggleTimer: 'Control+Alt+Shift+KeyP', newTimer: 'Control+Alt+Shift+KeyN', togglePopover: 'Control+Alt+Shift+KeyT' };

const COMMAND_WORDS: Record<ShortcutAction, string> = {
    toggleTimer: 'toggle-timer',
    newTimer: 'new-timer',
    togglePopover: 'toggle',
    toggleInsights: 'insights',
    showPresets: 'presets',
};

/** What to bind a key to in the desktop's own settings, where it gives apps no hotkeys (src-tauri: `from_args`). */
export const shortcutCommand = (command: string, action: ShortcutAction): string => `${command} ${COMMAND_WORDS[action]}`;

/**
 * The defaults still to hand out, in row order. A row the person bound is
 * theirs, and so is a combination they gave to another row: a default never
 * replaces a choice, it only fills a row nobody has touched.
 */
export const defaultsToApply = (shortcuts: Shortcuts, defaults: Partial<Shortcuts>): [ShortcutAction, string][] => {
    const taken = new Set(Object.values(shortcuts).filter(Boolean));
    return SHORTCUT_ACTIONS.flatMap((action): [ShortcutAction, string][] => {
        const accel = defaults[action];
        return accel && !shortcuts[action] && !taken.has(accel) ? [[action, accel]] : [];
    });
};

/** What the first-run card shows and, on "Turn on", binds. */
export interface ShortcutOffer {
    /** The rows on the card, in row order: the actions that have a default here. */
    actions: ShortcutAction[];
    /** Every binding as it would be after "Turn on"; the card edits this, not the live ones. */
    draft: Shortcuts;
}

/**
 * The card to show, or null when there is nothing to offer: a platform with
 * no defaults, or a person who has already bound every row it would fill.
 */
export const shortcutOffer = (shortcuts: Shortcuts, defaults: Partial<Shortcuts>): ShortcutOffer | null => {
    const fill = defaultsToApply(shortcuts, defaults);
    if (!fill.length) return null;
    return {
        actions: SHORTCUT_ACTIONS.filter((action) => defaults[action]),
        draft: { ...shortcuts, ...Object.fromEntries(fill) },
    };
};

/** The rows "Turn on" has to bind or unbind: where the card differs from what is live. */
export const offerChanges = (shortcuts: Shortcuts, draft: Shortcuts): [ShortcutAction, string][] =>
    SHORTCUT_ACTIONS.filter((action) => draft[action] !== shortcuts[action]).map((action) => [action, draft[action]]);

// Keys global-hotkey's parser understands, by shape: letters, digits, the
// function row and the numeric keypad.
const KEY_CODE = /^(?:Key[A-Z]|Digit[0-9]|F(?:[1-9]|1[0-9]|2[0-4])|Numpad[0-9])$/;

// …and the ones it names individually. CapsLock, NumLock, ScrollLock and
// Escape are left out on purpose: the first three are modes rather than keys,
// and Escape is how recording is cancelled.
const NAMED_KEYS = new Set([
    'Backquote',
    'Backslash',
    'BracketLeft',
    'BracketRight',
    'Comma',
    'Equal',
    'Minus',
    'Period',
    'Quote',
    'Semicolon',
    'Slash',
    'Backspace',
    'Delete',
    'End',
    'Enter',
    'Home',
    'Insert',
    'PageDown',
    'PageUp',
    'Space',
    'Tab',
    'ArrowDown',
    'ArrowLeft',
    'ArrowRight',
    'ArrowUp',
    'NumpadAdd',
    'NumpadDecimal',
    'NumpadDivide',
    'NumpadEnter',
    'NumpadEqual',
    'NumpadMultiply',
    'NumpadSubtract',
]);

/** Modifier order: the one macOS writes them in, ⌃⌥⇧⌘. */
const MODIFIER_SYMBOLS: [string, string][] = [
    ['Control', '⌃'],
    ['Alt', '⌥'],
    ['Shift', '⇧'],
    ['Super', '⌘'],
];

/** What each named key looks like on a macOS menu; the rest are their own name. */
const KEY_SYMBOLS: Record<string, string> = {
    Backquote: '`',
    Backslash: '\\',
    BracketLeft: '[',
    BracketRight: ']',
    Comma: ',',
    Equal: '=',
    Minus: '-',
    Period: '.',
    Quote: "'",
    Semicolon: ';',
    Slash: '/',
    Backspace: '⌫',
    Delete: '⌦',
    End: '↘',
    Enter: '↩',
    Home: '↖',
    Insert: '⌅',
    PageDown: '⇟',
    PageUp: '⇞',
    Space: '␣',
    Tab: '⇥',
    ArrowDown: '↓',
    ArrowLeft: '←',
    ArrowRight: '→',
    ArrowUp: '↑',
    NumpadAdd: '+',
    NumpadDecimal: '.',
    NumpadDivide: '/',
    NumpadEnter: '⌤',
    NumpadEqual: '=',
    NumpadMultiply: '*',
    NumpadSubtract: '−',
};

/**
 * The accelerator a keypress asks for, or null when it isn't one yet — a
 * modifier still on its own, an unsupported key, or a combination with no
 * modifier at all.
 *
 * Shift alone does not count as a modifier here: ⇧A is how a capital A is
 * typed, so binding it would swallow typing everywhere on the machine just as
 * a bare letter would. Command, Control or Option has to be in there.
 */
export const accelerator = (e: KeyboardEvent): string | null => {
    const key = e.code;
    if (!key || !(KEY_CODE.test(key) || NAMED_KEYS.has(key))) return null;
    if (!e.metaKey && !e.ctrlKey && !e.altKey) return null;
    const parts = MODIFIER_SYMBOLS.map(([name]) => name).filter(
        (name) =>
            (name === 'Control' && e.ctrlKey) || (name === 'Alt' && e.altKey) || (name === 'Shift' && e.shiftKey) || (name === 'Super' && e.metaKey),
    );
    return [...parts, key].join('+');
};

/**
 * How the platform writes an accelerator. macOS: ⌃⌥⇧⌘ in that order, then the
 * key, all run together. Elsewhere the modifiers are words joined by "+", in
 * the order Windows writes them — Ctrl+Alt+Shift+Win+S — with `names` holding
 * the localized Ctrl (German keyboards say Strg) and what the Super key is
 * called: Win on Windows, Super on Linux.
 */
export const formatAccelerator = (accel: string, names?: { ctrl: string; super: string }): string => {
    if (!accel) return '';
    const parts = accel.split('+');
    const key = parts[parts.length - 1] ?? '';
    const modifiers = new Set(parts.slice(0, -1));
    const held = MODIFIER_SYMBOLS.filter(([name]) => modifiers.has(name));
    if (!names) return held.map(([, symbol]) => symbol).join('') + keyLabel(key);
    const words: Record<string, string> = { Control: names.ctrl, Alt: 'Alt', Shift: 'Shift', Super: names.super };
    return [...held.map(([name]) => words[name]), keyWord(key)].join('+');
};

/** What the Super key is called on a platform that is not Apple's. */
export const superKeyName = (platform: string): string => (/^win/i.test(platform) ? 'Win' : 'Super');

/** Keys as Windows and Linux menus name them: words, not macOS's glyphs. */
const KEY_WORDS: Record<string, string> = {
    Backspace: 'Backspace',
    Delete: 'Del',
    End: 'End',
    Enter: 'Enter',
    Home: 'Home',
    Insert: 'Ins',
    PageDown: 'PgDn',
    PageUp: 'PgUp',
    Space: 'Space',
    Tab: 'Tab',
    NumpadEnter: 'Num Enter',
};

const keyWord = (key: string): string => {
    if (KEY_WORDS[key]) return KEY_WORDS[key];
    if (key.startsWith('Numpad') && /\d$/.test(key)) return `Num ${key.slice(6)}`;
    return keyLabel(key);
};

const keyLabel = (key: string): string => {
    if (KEY_SYMBOLS[key]) return KEY_SYMBOLS[key];
    if (key.startsWith('Key')) return key.slice(3);
    if (key.startsWith('Digit')) return key.slice(5);
    if (key.startsWith('Numpad')) return key.slice(6);
    return key; // F1…F24, and anything a future parser learns
};

/**
 * `action` bound to `accel`. A combination can only mean one thing, so the new
 * binding wins and whichever row held it before is left unbound — the rule the
 * caller then has to carry over to the shell, freeing the old row first.
 */
export const assignShortcut = (shortcuts: Shortcuts, action: ShortcutAction, accel: string): Shortcuts => {
    const next = { ...shortcuts, [action]: accel };
    if (!accel) return next;
    for (const other of SHORTCUT_ACTIONS) {
        if (other !== action && next[other] === accel) next[other] = '';
    }
    return next;
};
