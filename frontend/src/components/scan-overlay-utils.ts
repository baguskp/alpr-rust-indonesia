export const DETECTION_FLASH_MS = 1800;
export const DETECTION_FADE_MS = 450;

export function isRecentDetection(
  timestamp: string | null | undefined,
  now = Date.now(),
  windowMs = DETECTION_FLASH_MS,
): boolean {
  if (!timestamp) return false;
  const time = Date.parse(timestamp);
  return Number.isFinite(time) && now - time >= 0 && now - time <= windowMs;
}
