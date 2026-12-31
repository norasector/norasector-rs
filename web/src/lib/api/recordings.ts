import { primarySystem } from './systems';
import { apiFetch } from './client';
import type { Recording, RecordingsMap } from './types';

export async function fetchRecordings(channelPath: string): Promise<RecordingsMap> {
  return apiFetch<RecordingsMap>(`/recordings/${channelPath}`, { cache: 'no-store' });
}

export async function fetchRecordingsForChannel(
  systemId: number,
  tgid: number,
  limit = 250,
  offset = 0,
  signal?: AbortSignal,
): Promise<RecordingsMap> {
  const page = offset ? `&offset=${offset}` : '';
  return apiFetch<RecordingsMap>(`/recordings/s${systemId}c${tgid}?limit=${limit}${page}`, {
    cache: 'no-store', signal,
  });
}

export async function fetchRecentRecordings(
  tgids: number[],
  systemId = primarySystem,
  limit = 100,
): Promise<Recording[]> {
  return apiFetch<Recording[]>(
    `/api/recordings/recent?system_id=${systemId}&tgids=${tgids.join(',')}&limit=${limit}`,
  );
}
