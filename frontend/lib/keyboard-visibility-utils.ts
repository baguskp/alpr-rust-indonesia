export type TextFocusTarget = {
  tagName?: string | null;
  contentEditable?: string | null;
};

export function hasTextEntryFocus(target: TextFocusTarget | null): boolean {
  if (!target) return false;
  const tagName = target.tagName?.toUpperCase();
  return tagName === 'INPUT' || tagName === 'TEXTAREA' || target.contentEditable === 'true';
}

export function isKeyboardViewportOpen({
  viewportHeight,
  layoutHeight,
  textEntryFocused,
}: {
  viewportHeight: number;
  layoutHeight: number;
  textEntryFocused: boolean;
}): boolean {
  return textEntryFocused && layoutHeight - viewportHeight > 120;
}
