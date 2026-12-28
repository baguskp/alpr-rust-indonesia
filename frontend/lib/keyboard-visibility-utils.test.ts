import assert from 'node:assert/strict';
import test from 'node:test';
import { hasTextEntryFocus, isKeyboardViewportOpen } from './keyboard-visibility-utils.ts';

test('recognizes text-entry focus without relying on browser constructors', () => {
  assert.equal(hasTextEntryFocus({ tagName: 'INPUT' }), true);
  assert.equal(hasTextEntryFocus({ tagName: 'TEXTAREA' }), true);
  assert.equal(hasTextEntryFocus({ tagName: 'DIV', contentEditable: 'true' }), true);
  assert.equal(hasTextEntryFocus({ tagName: 'BUTTON' }), false);
  assert.equal(hasTextEntryFocus(null), false);
});

test('detects keyboard viewport shrink only while a text field is focused', () => {
  assert.equal(isKeyboardViewportOpen({ viewportHeight: 420, layoutHeight: 800, textEntryFocused: true }), true);
  assert.equal(isKeyboardViewportOpen({ viewportHeight: 680, layoutHeight: 800, textEntryFocused: true }), false);
  assert.equal(isKeyboardViewportOpen({ viewportHeight: 420, layoutHeight: 800, textEntryFocused: false }), false);
});
