import test from 'node:test'
import assert from 'node:assert/strict'
import { canManageSettings, normalizeRole, roleLabel } from './auth-access-utils.ts'

test('only admin can manage settings', () => {
  assert.equal(canManageSettings('admin'), true)
  assert.equal(canManageSettings('operator'), false)
  assert.equal(canManageSettings('viewer'), false)
})

test('labels roles for the user access UI', () => {
  assert.equal(roleLabel('admin'), 'Admin')
  assert.equal(roleLabel('operator'), 'Operator')
  assert.equal(roleLabel('viewer'), 'Viewer')
})

test('falls back to legacy claims without trusting unknown roles', () => {
  assert.equal(normalizeRole(undefined, true), 'admin')
  assert.equal(normalizeRole(undefined, false), 'operator')
  assert.equal(normalizeRole('user', false), 'viewer')
  assert.equal(normalizeRole('user', true), 'viewer')
  assert.equal(normalizeRole('viewer'), 'viewer')
})
