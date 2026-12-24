import { apiFetch } from './client';
import type { LayerResponse } from './types';

export async function fetchLayer(systemId: number, layer: string): Promise<LayerResponse> {
  return apiFetch<LayerResponse>(`/systems/${systemId}/layers/${layer}`);
}
