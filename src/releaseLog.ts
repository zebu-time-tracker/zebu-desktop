// What changed in each release, in the words a person using the app would use.
// The log is src/releases.json, newest first and in English only: it travels
// inside the build, so the notes of the running version and the ones before it
// need no network. latest.json carries the same list (`changelog`, see
// scripts/updater-manifest.mjs), which is how a build shows the notes of a
// release newer than itself.
import { compareVersions } from './updateInfo.ts';

export interface Release {
    version: string;
    /** YYYY-MM-DD */
    date: string;
    notes: string[];
}

const VERSION = /^\d+\.\d+\.\d+$/;

/** A log from the network, made safe to render: anything that is not a release with notes is dropped. */
export function readReleases(value: unknown): Release[] {
    if (!Array.isArray(value)) return [];
    return value.flatMap((r) => {
        if (!r || typeof r.version !== 'string' || !VERSION.test(r.version) || !Array.isArray(r.notes)) return [];
        const notes = r.notes.filter((n: unknown): n is string => typeof n === 'string' && n.trim() !== '');
        const date = typeof r.date === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(r.date) ? r.date : '';
        return notes.length ? [{ version: r.version, date, notes }] : [];
    });
}

/** Both lists as one, newest first; `first` wins where both have a version. */
export function mergeReleases(first: Release[], second: Release[]): Release[] {
    const known = new Set(first.map((r) => r.version));
    return [...first, ...second.filter((r) => !known.has(r.version))].sort((a, b) => compareVersions(b.version, a.version));
}

/** The releases after `current`, up to and including `offered`: what an update would bring. */
export function releasesBetween(log: Release[], current: string, offered: string): Release[] {
    if (!VERSION.test(current) || !VERSION.test(offered)) return [];
    return log.filter((r) => compareVersions(r.version, current) > 0 && compareVersions(r.version, offered) <= 0);
}

/**
 * Whether to say "Updated to X" at launch. `seen` is the version that last ran
 * here, null when none was recorded: then only an install already signed in has
 * been updated, and one that is not is new and has nothing to catch up on.
 */
export function justUpdated(seen: string | null, current: string, signedIn: boolean): boolean {
    if (!VERSION.test(current)) return false;
    if (seen === null || !VERSION.test(seen)) return signedIn;
    return compareVersions(current, seen) > 0;
}
