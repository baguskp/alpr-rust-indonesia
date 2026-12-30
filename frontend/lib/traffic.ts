import { useQuery } from '@tanstack/react-query';
import { AXIOS_INSTANCE } from '@/lib/rust_api/custom-axios';
import type { TrafficDirection } from './traffic-utils';

export interface TrafficCameraTotal {
  camera_id: number | null;
  camera_name: string | null;
  entries: number;
  exits: number;
  total: number;
}

export interface TrafficVehicleClassTotal {
  vehicle_class: string;
  entries: number;
  exits: number;
  total: number;
}

export interface TrafficSummary {
  from: string;
  to: string;
  current_balance: number;
  opening_balance: number;
  corrections: number;
  period_corrections: number;
  entries: number;
  exits: number;
  total: number;
  current_entries: number;
  current_exits: number;
  cameras: TrafficCameraTotal[];
  vehicle_classes: TrafficVehicleClassTotal[];
}

export interface TrafficCrossing {
  id: number;
  camera_id: number | null;
  camera_name: string | null;
  plate_read_id: number | null;
  occurred_at: string;
  direction: TrafficDirection;
  vehicle_class: string;
  detector_confidence: number;
  bbox: string;
  plate: string | null;
  evidence_path: string | null;
  created_at: string;
}

export interface TrafficCrossingsResponse {
  items: TrafficCrossing[];
  total: number;
  limit: number;
  offset: number;
}

export interface TrafficAdjustmentPayload {
  amount: number;
  kind: 'opening_balance' | 'correction';
  reason: string;
  effective_at: string;
}

export interface TrafficAdjustmentResponse extends TrafficAdjustmentPayload {
  id: number;
  actor_user_id: number | null;
  created_at: string;
}

export interface TrafficPeriodParams {
  from?: string;
  to?: string;
  camera_id?: number;
}

export interface TrafficCrossingsParams extends TrafficPeriodParams {
  limit?: number;
  offset?: number;
}

export const trafficApi = {
  summary: (params: TrafficPeriodParams = {}) =>
    AXIOS_INSTANCE.get<TrafficSummary>('/api/traffic/summary', { params }).then((response) => response.data),
  crossings: (params: TrafficCrossingsParams = {}) =>
    AXIOS_INSTANCE.get<TrafficCrossingsResponse>('/api/traffic/crossings', { params }).then((response) => response.data),
  adjust: (payload: TrafficAdjustmentPayload) =>
    AXIOS_INSTANCE.post<TrafficAdjustmentResponse>('/api/traffic/adjustments', payload).then((response) => response.data),
};

export const trafficKeys = {
  summary: (params: TrafficPeriodParams) => ['traffic', 'summary', params] as const,
  crossings: (params: TrafficCrossingsParams) => ['traffic', 'crossings', params] as const,
};

export function useTrafficSummary(params: TrafficPeriodParams, enabled = true) {
  return useQuery({
    queryKey: trafficKeys.summary(params),
    queryFn: () => trafficApi.summary(params),
    enabled,
    refetchInterval: 5_000,
  });
}

export function useTrafficCrossings(params: TrafficCrossingsParams, enabled = true) {
  return useQuery({
    queryKey: trafficKeys.crossings(params),
    queryFn: () => trafficApi.crossings(params),
    enabled,
    refetchInterval: 5_000,
  });
}
