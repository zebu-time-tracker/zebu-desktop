// The release notes as zebu.work has them (src/desktop-changelog.md in
// zebu-public-web), so their wording can change without a new build. Rust
// fetches them: the site sends no CORS headers. Without an answer the notes in
// the build stay up.
import { invoke } from '@tauri-apps/api/core';
import { ref } from 'vue';
import { readReleases, type Release } from './releaseLog';

export const siteReleases = ref<Release[]>([]);

/** Called when the notes are about to be read, not on a schedule. */
export async function loadSiteReleases(): Promise<void> {
    const log = readReleases(await invoke('site_changelog').catch(() => null));
    if (log.length) siteReleases.value = log;
}
