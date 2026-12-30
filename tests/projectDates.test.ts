import assert from 'node:assert/strict';
import { test } from 'node:test';
import { endedDate, takesTimeOn } from '../src/projectDates.ts';

const blocking = { ends_on: '2026-12-23', tracking_ends_on: '2026-12-23' };
const open = { ends_on: '2026-12-23', tracking_ends_on: null };

test('a project that blocks time takes it up to and on its last day', () => {
    assert.equal(takesTimeOn(blocking, '2026-12-22'), true);
    assert.equal(takesTimeOn(blocking, '2026-12-23'), true);
    assert.equal(takesTimeOn(blocking, '2026-12-24'), false);
});

test('a project that only ended, or a workspace that sends no dates, takes time on any day', () => {
    assert.equal(takesTimeOn(open, '2027-01-01'), true);
    assert.equal(takesTimeOn({}, '2027-01-01'), true);
    assert.equal(takesTimeOn(null, '2027-01-01'), true);
});

test('a project reads as ended from the day after its last, blocking or not', () => {
    for (const project of [blocking, open]) {
        assert.equal(endedDate(project, '2026-12-22', '2026-12-31', 'en-US'), '');
        assert.equal(endedDate(project, '2026-12-23', '2026-12-31', 'en-US'), '');
        assert.equal(endedDate(project, '2026-12-24', '2026-12-31', 'en-US'), 'Dec 23');
    }
    assert.equal(endedDate({}, '2026-12-24', '2026-12-31', 'en-US'), '');
    assert.equal(endedDate(null, '2026-12-24', '2026-12-31', 'en-US'), '');
});

test('the end date follows the locale, and carries its year once that is not this one', () => {
    assert.equal(endedDate(open, '2026-12-31', '2026-12-31', 'de'), '23. Dez.');
    assert.equal(endedDate(open, '2027-01-02', '2027-01-02', 'en-US'), 'Dec 23, 2026');
});
