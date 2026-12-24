import { apiFetch } from './client';

export interface LastSeenEntry {
  system_id: number;
  tgid: number;
  last_seen_ms: number;
}

export async function fetchLastSeen(): Promise<LastSeenEntry[]> {
  return apiFetch<LastSeenEntry[]>('/activity/last-seen');
}
