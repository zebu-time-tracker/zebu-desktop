import assert from 'node:assert/strict';
import { test } from 'node:test';
import { noWidow, noWidowWork } from '../src/widow.ts';

const shown = (text: string) => noWidow(text).replaceAll('\u00a0', '_').replaceAll('\u2060', '^');

test('the last word keeps the one before it', () => {
    assert.equal(shown('Kafka cluster upgrade'), 'Kafka cluster_upgrade');
});

test('a dash does not count as a word, and no line breaks after it', () => {
    assert.equal(shown('DevOps Data Engineering Project - 2026'), 'DevOps Data Engineering Project_-^_2026');
});

test('one or two words, and long last words, are left alone', () => {
    for (const text of ['', 'Internal', 'Mobile app', 'Design - Review', 'The Donaudampfschifffahrt Elektrizitäten']) assert.equal(noWidow(text), text);
});

test('a task and its notes are tied as one text and given back as two', () => {
    const shownWork = (task: string | null, notes: string | null) => Object.values(noWidowWork(task, notes)).map((x) => x.replaceAll('\u00a0', '_').replaceAll('\u2060', '^'));
    assert.deepEqual(shownWork('Backend Development', 'Review'), ['Backend Development', '_-^_', 'Review']);
    assert.deepEqual(shownWork('Meetings', 'Sprint planning  for 2027'), ['Meetings', ' - ', 'Sprint planning  for_2027']);
    assert.deepEqual(shownWork('Print and design', null), ['Print and_design', '', '']);
    assert.deepEqual(shownWork(null, 'Cover layout draft'), ['', '', 'Cover layout_draft']);
});
