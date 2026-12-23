import assert from 'node:assert/strict';
import { test } from 'node:test';
import { onWidthChange } from '../src/fitWindow.ts';

test('the content is measured again when the width settles, not when the height does', () => {
    const target = Object.assign(new EventTarget(), { innerWidth: 200 });
    let measured = 0;
    const stop = onWidthChange(() => (measured += 1), target as never);
    const resize = (width: number) => {
        target.innerWidth = width;
        target.dispatchEvent(new Event('resize'));
    };
    resize(200);
    assert.equal(measured, 0, 'only the height changed');
    resize(330);
    assert.equal(measured, 1);
    resize(330);
    assert.equal(measured, 1);
    stop();
    resize(400);
    assert.equal(measured, 1);
});
