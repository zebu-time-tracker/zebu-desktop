import assert from 'node:assert/strict';
import { test } from 'node:test';
import { budgetLevel, formatAmount, formatHours, shownStats, uninvoicedText, withRunning } from '../src/entryStats.ts';

test('uninvoiced time is a plain hour count', () => {
    assert.equal(formatHours(0, 'en'), '0h');
    assert.equal(formatHours(1, 'en'), '0.1h'); // a few minutes are not nothing
    assert.equal(formatHours(90, 'en'), '1.5h');
    assert.equal(formatHours(120, 'en'), '2h');
    assert.equal(formatHours(570, 'en'), '9.5h');
    assert.equal(formatHours(593, 'en'), '9.9h');
    assert.equal(formatHours(610, 'en'), '10h');
    assert.equal(formatHours(1920, 'en'), '32h');
    assert.equal(formatHours(60 * 250, 'en'), '250h'); // never days
});

test('hours use the locale decimal separator and hour unit', () => {
    assert.equal(formatHours(90, 'de'), '1,5h');
    assert.equal(formatHours(90, 'ja', '時間'), '1.5時間');
});

test('budget turns amber from 60% and red from 80%', () => {
    assert.equal(budgetLevel(0), 'ok');
    assert.equal(budgetLevel(59), 'ok');
    assert.equal(budgetLevel(60), 'warn');
    assert.equal(budgetLevel(79), 'warn');
    assert.equal(budgetLevel(80), 'alarm');
    assert.equal(budgetLevel(140), 'alarm');
});

const all = { showUninvoiced: true, showAmounts: true, showBudgets: true };

test('settings take the uninvoiced hours, the amount and the budget off a row', () => {
    const stats = { uninvoiced_minutes: 90, uninvoiced_amount: 15000, currency: 'EUR', budget_pct: 65 };
    assert.deepEqual(shownStats(stats, all), stats);
    assert.deepEqual(shownStats(stats, { ...all, showUninvoiced: false }), { ...stats, uninvoiced_minutes: null });
    assert.deepEqual(shownStats(stats, { ...all, showAmounts: false }), { ...stats, uninvoiced_amount: null });
    assert.deepEqual(shownStats(stats, { ...all, showBudgets: false }), { ...stats, budget_pct: null });
    assert.equal(shownStats(stats, { showUninvoiced: false, showAmounts: false, showBudgets: false }), null); // no empty line
    assert.equal(shownStats(null, all), null);
    // a person who may not see them: nothing, not "0h"
    assert.equal(shownStats({}, all), null);
    // a project with no budget has nothing left once the hours are off
    assert.equal(shownStats({ uninvoiced_minutes: 90, budget_pct: null }, { ...all, showUninvoiced: false }), null);
});

test('no amount without anything to bill, a rate, or a server that sends it', () => {
    for (const uninvoiced_amount of [0, 49, null, undefined]) {
        assert.equal(shownStats({ uninvoiced_minutes: 0, uninvoiced_amount, currency: 'EUR' }, all)?.uninvoiced_amount, null);
    }
});

test('hours and amount read as one, in whole units of the currency', () => {
    const stats = { uninvoiced_minutes: 780, uninvoiced_amount: 117249, currency: 'EUR', budget_pct: null };
    assert.equal(uninvoicedText(stats, 'en'), '13h\u00a0\u2009·\u00a0\u2009€1,172');
    assert.equal(uninvoicedText({ ...stats, uninvoiced_minutes: null }, 'en'), '€1,172');
    assert.equal(uninvoicedText({ ...stats, uninvoiced_amount: null }, 'en'), '13h');
    assert.equal(formatAmount(117249, 'EUR', 'de'), '1.172\u00a0€');
});

test('a running timer adds its minutes and what they are worth', () => {
    const stats = { total_minutes: 100, uninvoiced_minutes: 60, uninvoiced_amount: 10000, running_rate_amount: 9000 };
    assert.deepEqual(withRunning(stats, 20, true), { ...stats, total_minutes: 120, uninvoiced_minutes: 80, uninvoiced_amount: 13000 });
    assert.deepEqual(withRunning({ ...stats, running_rate_amount: null }, 20, false), { ...stats, running_rate_amount: null, total_minutes: 120 });
    // what the server left out stays out
    assert.deepEqual(withRunning({ total_minutes: 100 }, 20, true), { total_minutes: 120 });
});
