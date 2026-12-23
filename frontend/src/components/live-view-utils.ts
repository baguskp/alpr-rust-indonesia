type ActiveDetection = { plate?: string | null } | null | undefined;

export function activeDetectionPlate(detection: ActiveDetection): string | null {
  const plate = detection?.plate?.trim();
  return plate || null;
}
