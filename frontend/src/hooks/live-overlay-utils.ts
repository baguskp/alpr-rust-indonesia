export interface RealtimePlateEvent {
  id?: number | null;
  plate: string;
  confidence: number;
  was_allowed: boolean;
  camera_id?: number | null;
  timestamp: string;
  detection_status?: string | null;
  verification_status?: string | null;
}

function eventKey(event: RealtimePlateEvent): string {
  return event.id == null
    ? `${event.camera_id ?? ''}:${event.plate}:${event.timestamp}`
    : `id:${event.id}`;
}

export function mergeRealtimePlateEvents(
  current: RealtimePlateEvent[],
  incoming: RealtimePlateEvent[],
  limit = 40,
): RealtimePlateEvent[] {
  const correctedKeys = new Set(
    [...incoming, ...current]
      .filter((event) => event.verification_status?.toUpperCase() === 'CORRECTED')
      .map(eventKey),
  );
  const merged = new Map<string, RealtimePlateEvent>();
  for (const event of [...incoming, ...current]) {
    const key = eventKey(event);
    if (correctedKeys.has(key) || event.verification_status?.toUpperCase() === 'CORRECTED') continue;
    merged.set(key, event);
  }
  return [...merged.values()]
    .sort((left, right) => Date.parse(right.timestamp) - Date.parse(left.timestamp))
    .slice(0, limit);
}
