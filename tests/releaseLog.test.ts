import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { justUpdated, mergeReleases, readReleases, releasesBetween, shownReleases } from '../src/releaseLog.ts';
import { compareVersions } from '../src/updateInfo.ts';

const log = JSON.parse(readFileSync(new URL('../src/releases.json', import.meta.url), 'utf8'));
const r = (version: string, note = 'x') => ({ version, date: '2026-12-30', notes: [note] });

test('the log in the build is well formed, newest first, without duplicates', () => {
    assert.deepEqual(readReleases(log), log);
    for (let i = 1; i < log.length; i += 1) assert.equal(compareVersions(log[i - 1].version, log[i].version), 1);
    for (const release of log) assert.match(release.date, /^\d{4}-\d{2}-\d{2}$/);
});

test('a log from the network keeps only what can be shown', () => {
    assert.deepEqual(readReleases(undefined), []);
    assert.deepEqual(readReleases({}), []);
    assert.deepEqual(readReleases([null, 'x', { version: '1.0' }, { version: '1.0.0', notes: [] }, { version: '1.0.0', notes: [3] }]), []);
    assert.deepEqual(readReleases([{ version: '1.0.0', date: 'soon', notes: ['a', '', 3] }]), [{ version: '1.0.0', date: '', notes: ['a'] }]);
});

test('merges newest first, and the first list wins', () => {
    const merged = mergeReleases([r('0.2.9', 'fresh'), r('0.2.10')], [r('0.2.9', 'old'), r('0.2.8')]);
    assert.deepEqual(merged.map((x) => x.version), ['0.2.10', '0.2.9', '0.2.8']);
    assert.deepEqual(merged[1].notes, ['fresh']);
});

test('the site rewords a release, and announces none', () => {
    const shown = shownReleases([r('0.2.12', 'soon'), r('0.2.11', 'site'), r('0.2.9', 'site')], [r('0.2.11', 'manifest'), r('0.2.10', 'manifest')], [r('0.2.10', 'built'), r('0.2.9', 'built'), r('0.2.8', 'built')]);
    assert.deepEqual(shown.map((x) => `${x.version} ${x.notes[0]}`), ['0.2.11 site', '0.2.10 manifest', '0.2.9 site', '0.2.8 built']);
    assert.deepEqual(shownReleases([], [], [r('0.2.8')]), [r('0.2.8')]);
});

test('an update brings the releases after ours, up to the one on offer', () => {
    const all = [r('0.2.11'), r('0.2.10'), r('0.2.9'), r('0.2.8')];
    assert.deepEqual(releasesBetween(all, '0.2.8', '0.2.10').map((x) => x.version), ['0.2.10', '0.2.9']);
    assert.deepEqual(releasesBetween(all, '', '0.2.10'), []);
});

test('says "Updated" only after an update', () => {
    assert.equal(justUpdated('0.2.9', '0.2.10', true), true);
    assert.equal(justUpdated('0.2.10', '0.2.10', true), false);
    assert.equal(justUpdated('0.2.10', '0.2.9', true), false);
    // the first build with the log: signed in means it was here before
    assert.equal(justUpdated(null, '0.2.10', true), true);
    assert.equal(justUpdated(null, '0.2.10', false), false);
    assert.equal(justUpdated('0.2.9', '', true), false);
});
