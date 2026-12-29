import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { ProjectOption } from '../src/api.ts';
import { cardFor, clientOf, relativeDay } from '../src/lastTimer.ts';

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

test('the card takes its entry out of the list, so nothing is there twice (board #450)', () => {
    const e1 = { id: 'e1', locked: false };
    const e2 = { id: 'e2', locked: false };
    assert.deepEqual(cardFor('e1', [e1, e2], false), { row: e1, card: true });
    assert.deepEqual(cardFor('e1', [e1], false), { row: e1, card: true });
    // on another day, or an empty one, the card stands by itself
    assert.deepEqual(cardFor('e1', [e2], false), { row: null, card: true });
    assert.deepEqual(cardFor('e1', [], false), { row: null, card: true });
    // a locked entry keeps its row, and has no card
    assert.deepEqual(cardFor('e1', [{ ...e1, locked: true }, e2], false), { row: null, card: false });
    assert.deepEqual(cardFor('e1', [e1], true), { row: null, card: false });
});
