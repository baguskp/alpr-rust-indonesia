import assert from 'node:assert/strict';
import test from 'node:test';

import { paginationRange } from './pagination-utils.ts';

test('calculates the visible range and total pages for a page', () => {
  assert.deepEqual(paginationRange(2, 25, 63), {
    page: 2,
    totalPages: 3,
    start: 26,
    end: 50,
  });
  assert.deepEqual(paginationRange(1, 25, 0), {
    page: 1,
    totalPages: 1,
    start: 0,
    end: 0,
  });
});

test('clamps a page outside the available range', () => {
  assert.deepEqual(paginationRange(99, 10, 21), {
    page: 3,
    totalPages: 3,
    start: 21,
    end: 21,
  });
});
