import assert from 'node:assert/strict';
import { test } from 'node:test';
import { pie } from '../src/budgetPie.ts';

test('the slice is the used part, clockwise from the top', () => {
    assert.equal(pie(75).d, 'M8 8V1A7 7 0 1 1 1 8Z');
    assert.equal(pie(25).d, 'M8 8V1A7 7 0 0 1 15 8Z');
});

test('a used-up budget is a whole circle, and so is one overspent', () => {
    assert.ok(!pie(100).d.includes('V1'));
    assert.deepEqual(pie(140), pie(100));
});

test('nothing used still leaves a slice to see', () => {
    assert.deepEqual(pie(0), pie(6));
    assert.deepEqual(pie(-5), pie(6));
});
