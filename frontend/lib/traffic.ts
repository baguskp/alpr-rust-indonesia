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
  /** Immutable class from the detector. */
  vehicle_class: string;
  /** Class used in reports, preferring a human correction. */
  effective_vehicle_class: string;
  corrected_vehicle_class: string | null;
  is_correct: boolean | null;
  verification_status: string | null;
  verified_at: string | null;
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
  vehicle_class?: string;
  status?: 'unverified' | 'verified' | 'corrected' | 'unverifiable';
  limit?: number;
  offset?: number;
}

export interface VerifyTrafficCrossingPayload {
  correct: boolean;
  corrected_vehicle_class?: string;
  verification_status?: 'unverifiable';
}

export const trafficApi = {
  summary: (params: TrafficPeriodParams = {}) =>
    AXIOS_INSTANCE.get<TrafficSummary>('/api/traffic/summary', { params }).then((response) => response.data),
  crossings: (params: TrafficCrossingsParams = {}) =>
    AXIOS_INSTANCE.get<TrafficCrossingsResponse>('/api/traffic/crossings', { params }).then((response) => response.data),
  verifyCrossing: (id: number, payload: VerifyTrafficCrossingPayload) =>
    AXIOS_INSTANCE.patch<TrafficCrossing>(`/api/traffic/crossings/${id}/verify`, payload).then((response) => response.data),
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
