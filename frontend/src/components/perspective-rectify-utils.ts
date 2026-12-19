export type RectifyPoint = [number, number];

export function clampRectifyPoints(
  points: RectifyPoint[],
  width: number,
  height: number,
): RectifyPoint[] {
  return points.map(([x, y]) => [
    Math.max(0, Math.min(width - 1, x)),
    Math.max(0, Math.min(height - 1, y)),
  ]);
}
