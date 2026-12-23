import assert from 'node:assert/strict';
import test from 'node:test';

import { formatPlateBadge } from './plate-badge-utils.ts';

test('formats compact RI plate into spaced plate display', () => {
  assert.equal(formatPlateBadge('b9721kyw'), 'B 9721 KYW');
  assert.equal(formatPlateBadge('W8136UK'), 'W 8136 UK');
  assert.equal(formatPlateBadge('L9496UF'), 'L 9496 UF');
});

test('keeps already spaced and uncertain plate patterns readable', () => {
  assert.equal(formatPlateBadge('B 9721 KYW'), 'B 9721 KYW');
  assert.equal(formatPlateBadge('?958UH'), '? 958 UH');
  assert.equal(formatPlateBadge(''), '—');
});
