import type { TrafficCameraTotal, TrafficVehicleClassTotal } from './traffic';

export interface TrafficDisplaySummary {
  group_name: string;
  group_slug: string;
  from: string;
  to: string;
  current_balance: number;
  entries: number;
  exits: number;
  total: number;
  cameras: TrafficCameraTotal[];
  vehicle_classes: TrafficVehicleClassTotal[];
}

export async function fetchTrafficDisplay(slug: string, token: string): Promise<TrafficDisplaySummary> {
  const response = await fetch(
    `/api/display/groups/${encodeURIComponent(slug)}/traffic?token=${encodeURIComponent(token)}`,
  );
  if (!response.ok) throw new Error('URL display traffic tidak valid');
  return response.json() as Promise<TrafficDisplaySummary>;
}
