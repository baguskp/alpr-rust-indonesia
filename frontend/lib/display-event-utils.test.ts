import assert from 'node:assert/strict';
import test from 'node:test';
import { getDisplayEventLayout } from '../src/components/display-event-utils.ts';

test('marks only the newest display event as featured', () => {
  assert.equal(getDisplayEventLayout(0), 'featured');
  assert.equal(getDisplayEventLayout(1), 'compact');
  assert.equal(getDisplayEventLayout(2), 'compact');
});
