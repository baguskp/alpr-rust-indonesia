import assert from 'node:assert/strict';
import test from 'node:test';
import { formatDisplayClock, getDisplayConnectionState } from '../src/components/display-header-utils.ts';

test('formats the display clock with an Indonesian date and time', () => {
  const formatted = formatDisplayClock(new Date('2026-12-21T08:14:40Z'));

  assert.match(formatted, /2026/);
  assert.ok(formatted.length > 10);
});

test('maps websocket connection states to operator-facing status', () => {
  assert.deepEqual(getDisplayConnectionState('connected'), { label: 'LIVE', tone: 'live' });
  assert.deepEqual(getDisplayConnectionState('reconnecting'), { label: 'Menghubungkan ulang…', tone: 'warning' });
  assert.deepEqual(getDisplayConnectionState('invalid URL'), { label: 'URL tidak valid', tone: 'offline' });
});
