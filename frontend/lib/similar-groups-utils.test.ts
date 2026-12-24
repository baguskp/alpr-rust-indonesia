import assert from 'node:assert/strict';
import test from 'node:test';

import { visibleSimilarGroups } from './similar-groups-utils.ts';

const groups = [
  {
    items: [
      { id: 1, verification_status: 'VERIFIED' },
      { id: 2, verification_status: null },
      { id: 3, verification_status: 'CORRECTED' },
    ],
  },
  {
    items: [
      { id: 4, verification_status: null },
      { id: 5, verification_status: 'UNCERTAIN' },
    ],
  },
];

test('hides reviewed items from similar groups by default', () => {
  const result = visibleSimilarGroups(groups, '');
  assert.deepEqual(result.map((group) => group.items.map((item) => item.id)), [[4, 5]]);
});

test('keeps all items when an explicit status filter is active', () => {
  const result = visibleSimilarGroups(groups, 'verified');
  assert.equal(result.length, 2);
  assert.equal(result[0].items.length, 3);
});
