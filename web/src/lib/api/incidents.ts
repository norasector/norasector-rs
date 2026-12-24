import { apiFetch } from './client';
import type { Incident } from './types';

export async function fetchIncidents(): Promise<Incident[]> {
  return apiFetch<Incident[]>('/incidents');
}
