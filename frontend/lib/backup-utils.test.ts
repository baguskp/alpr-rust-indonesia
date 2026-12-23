import assert from 'node:assert/strict';
import test from 'node:test';
import { isRestoreConfirmationValid, safeBackupFilename } from './backup-utils.ts';

test('requires exact restore confirmation', () => {
  assert.equal(isRestoreConfirmationValid('RESTORE'), true);
  assert.equal(isRestoreConfirmationValid('restore'), false);
  assert.equal(isRestoreConfirmationValid('RESTORE '), false);
});

test('creates a safe timestamped filename', () => {
  assert.match(
    safeBackupFilename('full', '2026-12-23T10:20:30Z'),
    /^vista-full-20261223-102030\.zip$/,
  );
});
