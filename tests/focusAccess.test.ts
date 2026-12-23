import assert from 'node:assert/strict';
import { test } from 'node:test';
import { focusAccessNote } from '../src/focusAccess.ts';

test('what is missing for focus tracking is said once, with a button only where one helps', () => {
    assert.equal(focusAccessNote('ok'), null);
    // the settings row says this one itself, beside the switched-off box
    assert.equal(focusAccessNote('unsupported'), null);
    assert.equal(focusAccessNote('titles')?.button, 'focus.allowTitles');
    assert.equal(focusAccessNote('extension')?.button, 'focus.installExtension');
    assert.equal(focusAccessNote('relogin')?.button, undefined);
});
