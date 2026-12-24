import { apiFetch } from './client';
import type { Aircraft } from '../state/aircraft.svelte';

export async function fetchAircraft(): Promise<Aircraft[]> {
  return apiFetch<Aircraft[]>('/api/aircraft');
}

export interface TrailPoint {
  lat: number;
  lon: number;
}

export async function fetchAircraftTrails(): Promise<Record<string, TrailPoint[]>> {
  return apiFetch<Record<string, TrailPoint[]>>('/api/aircraft/trails');
}
