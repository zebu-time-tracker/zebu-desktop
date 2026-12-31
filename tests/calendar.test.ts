import assert from 'node:assert/strict';
import { test } from 'node:test';
import { addDays, addMonths, heat, monthGrid, weekStartOf } from '../src/calendar.ts';

test('months step over a year end', () => {
    assert.equal(addMonths('2026-12', 1), '2027-01');
    assert.equal(addMonths('2027-01', -1), '2026-12');
});

test('days step over a month end and a leap day', () => {
    assert.equal(addDays('2026-12-31', 1), '2027-01-01');
    assert.equal(addDays('2028-03-01', -1), '2028-02-29');
});

test('a week starts on Monday', () => {
    assert.equal(weekStartOf('2026-12-31'), '2026-12-28');
    assert.equal(weekStartOf('2026-12-28'), '2026-12-28');
    assert.equal(weekStartOf('2027-01-03'), '2026-12-28'); // a Sunday
});

test('the grid is whole weeks holding only the month', () => {
    const december = monthGrid('2026-12');
    assert.equal(december.length, 35);
    assert.deepEqual(december.slice(0, 3), [null, '2026-12-01', '2026-12-02']);
    assert.equal(december[31], '2026-12-31');
    assert.deepEqual(december.slice(32), [null, null, null]);
    // February 2027 starts on a Monday and fills four weeks exactly
    assert.equal(monthGrid('2027-02').length, 28);
    // August 2026 starts on a Saturday
    assert.equal(monthGrid('2026-08').length, 42);
});

test('the tint grows with the hours', () => {
    assert.deepEqual([0, 1, 120, 121, 240, 420, 421, 900].map(heat), [0, 1, 1, 2, 2, 3, 4, 4]);
});
