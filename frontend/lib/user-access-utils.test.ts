import test from 'node:test'
import assert from 'node:assert/strict'
import { accountStatusLabel, canDeactivateUser, defaultNewUserRole } from './user-access-utils.ts'

test('new accounts use the least-privileged role', () => {
  assert.equal(defaultNewUserRole, 'viewer')
})

test('self and last-admin deactivation are blocked in the UI', () => {
  assert.equal(canDeactivateUser({ self: true, lastActiveAdmin: false }), false)
  assert.equal(canDeactivateUser({ self: false, lastActiveAdmin: true }), false)
  assert.equal(canDeactivateUser({ self: false, lastActiveAdmin: false }), true)
})

test('renders account status labels', () => {
  assert.equal(accountStatusLabel(true), 'Aktif')
  assert.equal(accountStatusLabel(false), 'Nonaktif')
})
