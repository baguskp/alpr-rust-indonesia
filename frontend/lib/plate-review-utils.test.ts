import assert from 'node:assert/strict';
import test from 'node:test';

import { resolveBulkVerification, resolvePlateReview } from './plate-review-utils.ts';

test('unchanged readable plate is saved as verified', () => {
  assert.deepEqual(
    resolvePlateReview({
      unverifiable: false,
      original: 'B9024KYX',
      edited: 'B9024KYX',
      formatted: 'B 9024 KYX',
    }),
    { status: 'verified', correctedPlate: null },
  );
});

test('edited readable plate is saved as corrected', () => {
  assert.deepEqual(
    resolvePlateReview({
      unverifiable: false,
      original: 'B9024KYX',
      edited: 'B9054KYX',
      formatted: 'B 9054 KYX',
    }),
    { status: 'corrected', correctedPlate: 'B 9054 KYX' },
  );
});

test('unverifiable ignores plate edits and clears corrected plate', () => {
  assert.deepEqual(
    resolvePlateReview({
      unverifiable: true,
      original: 'B9024KYX',
      edited: 'B9054KYX',
      formatted: 'B 9054 KYX',
    }),
    { status: 'unverifiable', correctedPlate: null },
  );
});

test('bulk verification targets the same plate as verified', () => {
  assert.deepEqual(resolveBulkVerification('B1234XYZ', 'B1234XYZ'), { correct: true });
});

test('bulk verification targets a different plate as corrected', () => {
  assert.deepEqual(resolveBulkVerification('B1234XYZ', 'B1294XYZ'), {
    correct: false,
    corrected_plate: 'B1294XYZ',
  });
});
