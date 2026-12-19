import assert from 'node:assert/strict';
import test from 'node:test';
import { clampRectifyPoints } from '../src/components/perspective-rectify-utils.ts';

test('clamps response corners to the displayed source image bounds', () => {
  assert.deepEqual(
    clampRectifyPoints([[-4, 3], [99, 4], [98, 120], [2, 110]], 100, 100),
    [[0, 3], [99, 4], [98, 99], [2, 99]],
  );
});
