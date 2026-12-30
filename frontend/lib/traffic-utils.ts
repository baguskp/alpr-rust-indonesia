import type { UserRole } from './auth-access-utils';

export type TrafficMode = 'plate' | 'count' | 'both';
export type TrafficDirection = 'entry' | 'exit';
export type CountLine = [number, number, number, number];

export function parseCountLine(value: string | null | undefined): CountLine | null {
  if (!value?.trim()) return null;
  const parts = value.split(',').map((part) => Number(part.trim()));
  if (parts.length !== 4 || parts.some((part) => !Number.isFinite(part) || part < 0 || part > 100)) {
    return null;
  }
  if (parts[0] === parts[2] && parts[1] === parts[3]) return null;
  return [parts[0], parts[1], parts[2], parts[3]];
}

export function formatCountLine(line: CountLine | null | undefined): string {
  return line ? line.join(',') : '';
}

export function trafficModeNeedsLine(mode: TrafficMode): boolean {
  return mode === 'count' || mode === 'both';
}

export function canAdjustTraffic(role: UserRole | null | undefined): boolean {
  return role === 'admin';
}

export function trafficModeLabel(mode: TrafficMode): string {
  return mode === 'plate' ? 'Plate' : mode === 'count' ? 'Count' : 'Both';
}

export function trafficDirectionLabel(direction: TrafficDirection): string {
  return direction === 'entry' ? 'Masuk' : 'Keluar';
}

export function effectiveVehicleClass(raw: string, corrected?: string | null): string {
  return corrected?.trim() || raw;
}

export function vehicleReviewPayload(raw: string, selected: string):
  | { correct: true }
  | { correct: false; corrected_vehicle_class: string } {
  return raw === selected
    ? { correct: true }
    : { correct: false, corrected_vehicle_class: selected };
}
