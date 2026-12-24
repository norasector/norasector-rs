import { apiFetch } from './client';
import type { Summary } from '../state/summary.svelte';

export async function fetchSummary(): Promise<Summary[]> {
  return apiFetch<Summary[]>('/summary');
}
