export type DisplayEventLayout = 'featured' | 'compact';

export function getDisplayEventLayout(index: number): DisplayEventLayout {
  return index === 0 ? 'featured' : 'compact';
}
