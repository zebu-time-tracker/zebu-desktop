// Auto-update: the Tauri updater plugin fetches latest.json from
// app-downloads.zebu.work (endpoint + public key in tauri.conf.json),
// verifies the signature, and swaps the binary; the process plugin relaunches
// into the new build. The manifest names per-version URLs that never change,
// so the bytes downloaded are always the ones the signature was made for.
// Everything here is best-effort — an update check must never break the app.

import { invoke } from '@tauri-apps/api/core';
import { relaunch } from '@tauri-apps/plugin-process';
import { check, type Update } from '@tauri-apps/plugin-updater';
import { ref } from 'vue';
import { readReleases, type Release } from './releaseLog';
import { versionsBehind } from './updateInfo';
import { updateCheckDue } from './updateSchedule';

export type UpdateStatus = 'idle' | 'checking' | 'available' | 'upToDate' | 'downloading' | 'installing' | 'error' | 'system' | 'restart';

export const updateStatus = ref<UpdateStatus>('idle');
/** Version on offer while `available`/`downloading`/`installing`. */
export const updateVersion = ref('');
/** The version running now, as the updater saw it. */
export const updateCurrentVersion = ref('');
/** How many releases the running build is behind the one on offer; null when the manifest can't say. */
export const updateBehind = ref<number | null>(null);
/** The release notes in the manifest, which know releases newer than this build. */
export const updateReleases = ref<Release[]>([]);
/** 0–100 while downloading, when the server sends a Content-Length. */
export const updateProgress = ref<number | null>(null);
/** True while the sheet with the offered update is open; the footer's note opens it. */
export const updatePromptOpen = ref(false);

let pending: Update | null = null;
/** When the last check started (ms since epoch); 0 until the launch check. */
let lastCheckedAt = 0;

/** Looks for a newer release. `manual` surfaces "up to date"/errors; the launch check stays quiet unless something is available. */
export async function checkForUpdates(manual = false): Promise<void> {
    if (updateStatus.value === 'checking' || updateStatus.value === 'downloading' || updateStatus.value === 'installing') return;
    updateStatus.value = 'checking';
    lastCheckedAt = Date.now();
    // A Linux package install is updated by the system: there is nothing to
    // offer, only a restart to ask for once the files have been replaced.
    const source = await invoke<string>('update_source').catch(() => 'app');
    if (source === 'system' || source === 'restart') {
        pending = null;
        updateStatus.value = source;
        return;
    }
    try {
        const update = await check({ timeout: 15_000 });
        if (update) {
            pending = update;
            updateVersion.value = update.version;
            updateCurrentVersion.value = update.currentVersion;
            updateBehind.value = versionsBehind(update.currentVersion, update.version, update.rawJson?.releases);
            updateReleases.value = readReleases(update.rawJson?.changelog);
            updateStatus.value = 'available';
        } else {
            pending = null;
            updateStatus.value = manual ? 'upToDate' : 'idle';
        }
    } catch {
        // offline, endpoint not yet published, or not running inside Tauri
        pending = null;
        updateStatus.value = manual ? 'error' : 'idle';
    }
}

/** The quiet re-check: runs only when six hours have passed since the last one (see updateSchedule.ts). */
export function maybeCheckForUpdates(now = Date.now()): void {
    if (updateCheckDue(updateStatus.value, lastCheckedAt, now)) void checkForUpdates(false);
}

/** Downloads, installs and relaunches. On failure the current build keeps running. */
export async function installUpdate(): Promise<void> {
    const update = pending;
    if (!update) return;
    updatePromptOpen.value = false;
    updateStatus.value = 'downloading';
    updateProgress.value = null;
    let total = 0;
    let received = 0;
    try {
        await update.downloadAndInstall((event) => {
            if (event.event === 'Started') {
                total = event.data.contentLength ?? 0;
            } else if (event.event === 'Progress') {
                received += event.data.chunkLength;
                if (total > 0) updateProgress.value = Math.min(100, Math.round((received / total) * 100));
            } else if (event.event === 'Finished') {
                updateStatus.value = 'installing';
            }
        });
        await relaunch();
    } catch {
        updateStatus.value = 'error';
    }
}

/** Starts the version the system has already installed. */
export const restartToUpdate = (): Promise<void> => relaunch().catch(() => {});

/**
 * A newer copy may have been installed over this one since the last check,
 * while it sat in the tray: an update offered before that is already there, so
 * ask for a restart instead. Cheap, no network: runs each time the popover opens.
 */
export async function noticeReplaced(): Promise<void> {
    const busy = (): boolean => ['checking', 'downloading', 'installing'].includes(updateStatus.value);
    if (busy()) return;
    const source = await invoke<string>('update_source').catch(() => 'app');
    if (source !== 'restart' || busy()) return;
    pending = null;
    updatePromptOpen.value = false;
    updateStatus.value = 'restart';
}

/** "Later": close the sheet; the footer and the settings keep the offer. */
export function dismissUpdate(): void {
    updatePromptOpen.value = false;
}
