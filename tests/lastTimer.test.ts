import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { ProjectOption } from '../src/api.ts';
import { clientOf, offersLastTimer, relativeDay } from '../src/lastTimer.ts';

const project = (over: Partial<ProjectOption> = {}): ProjectOption => ({
    id: 'proj-1',
    name: 'Website',
    code: null,
    client: 'Acme',
    tasks: [],
    ...over,
});

test('clientOf finds the client in the timesheet projects', () => {
    assert.equal(clientOf([project()], 'proj-1'), 'Acme');
    assert.equal(clientOf([project({ client: null })], 'proj-1'), null);
    assert.equal(clientOf([project()], 'other'), null);
    assert.equal(clientOf(undefined, 'proj-1'), null);
});

test('relativeDay says how long ago in words', () => {
    const today = '2026-09-24';
    assert.equal(relativeDay('2026-09-24', today, 'en'), 'today');
    assert.equal(relativeDay('2026-09-23', today, 'en'), 'yesterday');
    assert.equal(relativeDay('2026-09-21', today, 'en'), '3 days ago');
    assert.equal(relativeDay('2026-09-16', today, 'en'), 'last week');
    assert.equal(relativeDay('2026-09-10', today, 'en'), '2 weeks ago');
    assert.equal(relativeDay('2026-08-20', today, 'en'), 'last month');
    assert.equal(relativeDay('2026-07-01', today, 'en'), '2 months ago');
    assert.equal(relativeDay('2025-09-01', today, 'en'), 'last year');
});

test('relativeDay counts calendar days across a month end', () => {
    assert.equal(relativeDay('2026-09-30', '2026-10-01', 'en'), 'yesterday');
});

test('relativeDay speaks the app locale', () => {
    assert.equal(relativeDay('2026-09-23', '2026-09-24', 'fr'), 'hier');
});

test('the last timer is offered only while today is empty', () => {
    const [yesterday, today] = ['2026-12-30', '2026-12-31'];
    assert.equal(offersLastTimer(yesterday, today, today, 0), true);
    // rows have their own play buttons
    assert.equal(offersLastTimer(yesterday, today, today, 1), false);
    // another day on show, however empty
    assert.equal(offersLastTimer(yesterday, '2026-12-29', today, 0), false);
    // today's own, but its row is gone: deleted
    assert.equal(offersLastTimer(today, today, today, 0), false);
    assert.equal(offersLastTimer(undefined, today, today, 0), false);
});
