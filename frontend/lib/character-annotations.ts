import { AXIOS_INSTANCE } from './rust_api/custom-axios';

export const CHARACTER_CLASSES = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('');

export type CharacterBox = {
  class_id: number;
  character: string;
  cx: number;
  cy: number;
  width: number;
  height: number;
  reviewed: boolean;
  source: 'proposal' | 'manual';
};

export type CharacterAnnotationQueueItem = {
  plate_read_id: number;
  label: string;
  image_variant: 'rectified' | 'native';
  source_filename: string;
  status: 'DRAFT' | 'VERIFIED' | 'REJECTED' | null;
  version: number | null;
};

export type CharacterAnnotationQueueResponse = {
  items: CharacterAnnotationQueueItem[];
  page: number;
  per_page: number;
  total: number;
  total_pages: number;
};

export type CharacterAnnotationDetail = {
  plate_read_id: number;
  label: string;
  image_variant: 'rectified' | 'native';
  source_filename: string;
  native_source_filename?: string | null;
  source_sha256: string;
  version: number;
  status: 'DRAFT' | 'VERIFIED' | 'REJECTED' | null;
  boxes: CharacterBox[];
  proposal_boxes: CharacterBox[];
};

export type CharacterAnnotationQueueParams = {
  status?: string;
  camera_id?: number;
  from?: string;
  to?: string;
  page?: number;
  per_page?: number;
};

export type SaveCharacterAnnotationPayload = {
  expected_version: number;
  boxes: CharacterBox[];
};

export type RectifyCharacterAnnotationPayload = {
  points?: [number, number][];
};

export type VersionPayload = { expected_version: number };

const basePath = '/api/character-annotations';

export async function getCharacterAnnotationQueue(
  params: CharacterAnnotationQueueParams = {},
): Promise<CharacterAnnotationQueueResponse> {
  const response = await AXIOS_INSTANCE.get<CharacterAnnotationQueueResponse>(`${basePath}/queue`, { params });
  return response.data;
}

export async function getCharacterAnnotation(id: number): Promise<CharacterAnnotationDetail> {
  const response = await AXIOS_INSTANCE.get<CharacterAnnotationDetail>(`${basePath}/${id}`);
  return response.data;
}

export async function rectifyCharacterAnnotation(
  id: number,
  points?: [number, number][],
): Promise<CharacterAnnotationDetail> {
  const response = await AXIOS_INSTANCE.post<CharacterAnnotationDetail>(`${basePath}/${id}/rectify`, { points });
  return response.data;
}

export async function saveCharacterAnnotation(
  id: number,
  payload: SaveCharacterAnnotationPayload,
): Promise<CharacterAnnotationDetail> {
  const response = await AXIOS_INSTANCE.put<CharacterAnnotationDetail>(`${basePath}/${id}`, payload);
  return response.data;
}

export async function reopenCharacterAnnotation(
  id: number,
  expected_version: number,
): Promise<CharacterAnnotationDetail> {
  const response = await AXIOS_INSTANCE.post<CharacterAnnotationDetail>(`${basePath}/${id}/reopen`, { expected_version });
  return response.data;
}

export async function verifyCharacterAnnotation(
  id: number,
  expected_version: number,
): Promise<CharacterAnnotationDetail> {
  const response = await AXIOS_INSTANCE.post<CharacterAnnotationDetail>(`${basePath}/${id}/verify`, { expected_version });
  return response.data;
}

export async function rejectCharacterAnnotation(
  id: number,
  expected_version: number,
  reason: string,
): Promise<CharacterAnnotationDetail> {
  const response = await AXIOS_INSTANCE.post<CharacterAnnotationDetail>(`${basePath}/${id}/reject`, {
    expected_version,
    reason,
  });
  return response.data;
}

export async function downloadCharacterAnnotationExport(): Promise<Blob> {
  const response = await AXIOS_INSTANCE.get<Blob>(`${basePath}/export`, { responseType: 'blob' });
  return response.data;
}
