// What the system still wants before Zebu can say which window is in front, and
// how that is put to the person. Rust answers `focus_access` (src-tauri:
// focus.rs); the words live in the locale catalogs.

export type FocusAccess =
    | 'ok'
    /** macOS: app names only, until Accessibility is allowed. */
    | 'titles'
    /** GNOME tells no app; a small extension of ours has to. */
    | 'extension'
    /** GNOME: the extension is there, and is read at the next login. */
    | 'relogin'
    | 'unsupported';

/** The line to show and the button that asks for it, or null when nothing is missing (or nothing can be done). */
export const focusAccessNote = (access: FocusAccess): { text: string; button?: string } | null => {
    switch (access) {
        case 'titles':
            return { text: 'focus.titlesBlocked', button: 'focus.allowTitles' };
        case 'extension':
            return { text: 'focus.extensionNeeded', button: 'focus.installExtension' };
        case 'relogin':
            return { text: 'focus.extensionRelogin' };
        default:
            return null;
    }
};
