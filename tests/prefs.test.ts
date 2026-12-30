import assert from 'node:assert/strict';
import { test } from 'node:test';
import { defaultPrefs, mergePrefs, readPrefs } from '../src/prefs.ts';

test('unreadable or missing storage is a fresh install', () => {
    assert.deepEqual(readPrefs(null), defaultPrefs());
    assert.deepEqual(readPrefs('{not json'), defaultPrefs());
    assert.deepEqual(readPrefs('null'), defaultPrefs());
});

test('stored values sit over the defaults, and every shortcut row is there', () => {
    const prefs = readPrefs(JSON.stringify({ appearance: 'dark', shortcuts: { toggleTimer: 'Alt+KeyT' } }));
    assert.equal(prefs.appearance, 'dark');
    assert.equal(prefs.hideOnBlur, true);
    assert.equal(prefs.shortcuts.toggleTimer, 'Alt+KeyT');
    assert.equal(prefs.shortcuts.newTimer, '');
});

test('a copy that already agrees is left alone, so two windows do not echo each other', () => {
    const mine = defaultPrefs();
    const shortcuts = mine.shortcuts;
    assert.equal(mergePrefs(mine, readPrefs(JSON.stringify(defaultPrefs()))), false);
    assert.equal(mine.shortcuts, shortcuts); // the same object: a deep watcher has nothing to see
});

test('only what the other window changed is taken', () => {
    const mine = defaultPrefs();
    const theirs = { ...defaultPrefs(), dock: true, shortcuts: { ...defaultPrefs().shortcuts, newTimer: 'Alt+KeyN' } };
    assert.equal(mergePrefs(mine, theirs), true);
    assert.equal(mine.dock, true);
    assert.equal(mine.shortcuts.newTimer, 'Alt+KeyN');
    assert.equal(mergePrefs(mine, theirs), false);
});
