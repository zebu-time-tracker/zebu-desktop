// Insights with the running timer added on top. Run with `npm test`.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Summary } from '../src/api.ts';
import { liveSummary, mondayOf } from '../src/summary.ts';

const base = (): Summary => ({
    today: 60,
    yesterday: 0,
    this_week: 100,
    last_week: 0,
    this_month: 200,
    last_month: 0,
    billable_pct_month: 50,
    month_by_day: Array(30).fill(0),
    year_by_month: Array(12).fill(0),
    uninvoiced_minutes: 10,
    uninvoiced_amounts: {},
    uninvoiced_total: 0,
    base_currency: 'EUR',
});

const TODAY = '2026-09-18';
const running = (date: string, is_billable = true) => ({ date, is_billable });

test('weeks start on Monday', () => {
    assert.equal(mondayOf('2026-09-18'), '2026-09-14');
    assert.equal(mondayOf('2026-09-14'), '2026-09-14');
    assert.equal(mondayOf('2026-09-20'), '2026-09-14');
    assert.equal(mondayOf('2027-01-01'), '2026-12-28');
});

test('a running timer today counts up in every figure it belongs to', () => {
    const live = liveSummary(base(), running(TODAY), 20, TODAY);
    assert.equal(live.today, 80);
    assert.equal(live.this_week, 120);
    assert.equal(live.this_month, 220);
    assert.equal(live.uninvoiced_minutes, 30);
    assert.equal(live.month_by_day[17], 20);
    assert.equal(live.year_by_month[8], 20);
});

test('figures that hold the running time already get nothing added: the timer is not counted twice', () => {
    // GET /api/summary without ?banked=1 adds the running stretch on the server and says so.
    const s = { ...base(), today: 80, live_included: true };
    assert.equal(liveSummary(s, running(TODAY), 20, TODAY), s);
});

test('nothing running, or nothing accrued yet, leaves the summary as the server sent it', () => {
    const s = base();
    assert.equal(liveSummary(s, null, 20, TODAY), s);
    assert.equal(liveSummary(s, running(TODAY), 0, TODAY), s);
});

test('a timer left running from last month only lands where it belongs', () => {
    const live = liveSummary(base(), running('2026-08-31'), 20, TODAY);
    assert.equal(live.today, 60);
    assert.equal(live.this_week, 100);
    assert.equal(live.this_month, 200);
    assert.equal(live.uninvoiced_minutes, 10);
    assert.ok(live.month_by_day.every((m) => m === 0));
    assert.equal(live.year_by_month[7], 20);
});

test('non-billable time never adds to the uninvoiced figure', () => {
    assert.equal(liveSummary(base(), running(TODAY, false), 20, TODAY).uninvoiced_minutes, 10);
});

test('a timer left running since yesterday counts in yesterday, and in last week or last month when that is where its day is', () => {
    // Friday 18 September: yesterday is in the same week and month.
    const thursday = liveSummary(base(), running('2026-09-17'), 20, TODAY);
    assert.equal(thursday.yesterday, 20);
    assert.equal(thursday.today, 60);
    assert.equal(thursday.this_week, 120);
    assert.equal(thursday.last_week, 0);

    // Monday 14 September: yesterday was last week.
    const sunday = liveSummary(base(), running('2026-09-13'), 20, '2026-09-14');
    assert.equal(sunday.yesterday, 20);
    assert.equal(sunday.this_week, 100);
    assert.equal(sunday.last_week, 20);

    // Thursday 1 October: yesterday was last month. January looks back to December.
    const september = liveSummary(base(), running('2026-09-30'), 20, '2026-10-01');
    assert.equal(september.yesterday, 20);
    assert.equal(september.this_month, 200);
    assert.equal(september.last_month, 20);
    assert.equal(liveSummary(base(), running('2026-12-31'), 20, '2027-01-01').last_month, 20);
});

test('a timer left running over New Year counts in last year', () => {
    const s = { ...base(), last_year_by_month: Array(12).fill(100) };
    const live = liveSummary(s, running('2026-12-31'), 20, '2027-01-01');
    assert.equal(live.last_year_by_month?.[11], 120);
    assert.deepEqual(live.year_by_month, Array(12).fill(0));
    assert.equal(s.last_year_by_month[11], 100);
});

test('a server that does not send last year is left at that', () => {
    assert.equal(liveSummary(base(), running('2026-12-31'), 20, '2027-01-01').last_year_by_month, undefined);
});
