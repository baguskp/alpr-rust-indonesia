import assert from 'node:assert/strict';
import test from 'node:test';

import {
  fleetPrefillCandidate,
  referencePlate,
  selectReferenceSuggestion,
  type HistoryFleetResponse,
  type HistoryReferenceCandidate,
} from './history-reference-utils.ts';

const candidate = (overrides: Partial<HistoryReferenceCandidate> = {}): HistoryReferenceCandidate => ({
  id: 1,
  plate: 'B1234XYZ',
  confidence: 0.95,
  camera_id: 4,
  timestamp: '2026-12-25T10:00:00Z',
  visual_distance: 20,
  score: 0.84,
  crop: 'previous.webp',
  verification_status: 'VERIFIED',
  corrected_plate: null,
  ...overrides,
});

test('uses the corrected plate as the trusted reference label', () => {
  assert.equal(referencePlate(candidate({
    plate: 'B1234X?Z',
    corrected_plate: 'B1234XYZ',
    verification_status: 'CORRECTED',
  })), 'B1234XYZ');
});

test('selects one strong trusted reference as the suggestion', () => {
  assert.deepEqual(
    selectReferenceSuggestion([candidate()]),
    candidate(),
  );
});

test('recognizes a legacy verified flag as a trusted reference', () => {
  assert.deepEqual(
    selectReferenceSuggestion([candidate({ verification_status: null, is_correct: true })]),
    candidate({ verification_status: null, is_correct: true }),
  );
});

test('does not suggest an unverified or ambiguous reference', () => {
  assert.equal(selectReferenceSuggestion([
    candidate({ verification_status: null, is_correct: null, score: 0.95 }),
  ]), null);
  assert.equal(selectReferenceSuggestion([
    candidate({ verification_status: null, is_correct: false, corrected_plate: null, score: 0.95 }),
  ]), null);
  assert.equal(selectReferenceSuggestion([
    candidate({ plate: 'B1234XYZ' }),
    candidate({ id: 2, plate: 'B1234XYW', score: 0.83 }),
  ]), null);
});

test('prefills only the strongest candidate for a doubtful fleet lookup', () => {
  const response: HistoryFleetResponse = {
    doubtful: true,
    min_confidence: 0.95,
    suggested: 'W8114UK',
    candidates: [{
      sample_id: 10,
      plate: 'W8114UK',
      count: 14,
      verified_count: 12,
      corrected_count: 2,
      last_seen: '2026-12-25T10:00:00Z',
      timestamp: '2026-12-25T10:00:00Z',
      camera_ids: [1, 4],
      confidence: 0.96,
      ocr_distance: 1,
      score: 0.9,
    }],
  };
  assert.equal(fleetPrefillCandidate(response)?.plate, 'W8114UK');
  assert.equal(fleetPrefillCandidate({ ...response, doubtful: false }), null);
  assert.equal(fleetPrefillCandidate({ ...response, suggested: null }), null);
});
