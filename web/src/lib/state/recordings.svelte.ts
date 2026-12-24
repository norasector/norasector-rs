import type { Recording, RecordingsMap } from '../api/types';
import { fetchRecentRecordings } from '../api/recordings';
import type { Clip } from '../webrtc/audio.svelte';

let recordings = $state<RecordingsMap>({});

export function getRecordingsState() {
  return {
    get recordings() {
      return recordings;
    },
  };
}

export function clipKey(r: Clip) {
  return `${r.system_id}:${r.tgid}:${r.correlation_id || Date.parse(r.timestamp)}`;
}

// A historical fetch, a WebRTC snapshot and a transcript may finish in any
// order. Keep both newer arrivals and text already received for older clips.
export function updateRecording(systemId: number, tgid: number, incoming: Recording[] | null) {
  if (!incoming?.length) return;
  recordings[systemId] ??= {};
  const system = recordings[systemId];
  const previous = system[tgid] ?? [];
  const byTime = new Map(previous.map((r) => [Date.parse(r.timestamp), r]));
  const byId = new Map(previous.filter((r) => r.correlation_id).map((r) => [r.correlation_id, r]));
  for (const r of incoming) {
    const time = Date.parse(r.timestamp);
    if (!Number.isFinite(time) || !r.file_url) continue;
    const old = (r.correlation_id && byId.get(r.correlation_id)) || byTime.get(time);
    if (old) byTime.delete(Date.parse(old.timestamp));
    const merged = {
      ...r,
      system_id: systemId,
      tgid,
      correlation_id: old?.correlation_id || r.correlation_id,
      speakers: r.speakers?.length ? r.speakers : old?.speakers,
      source_ids: r.source_ids?.length ? r.source_ids : old?.source_ids,
      transcription: old?.transcription || r.transcription,
    };
    byTime.set(time, merged);
    if (merged.correlation_id) byId.set(merged.correlation_id, merged);
  }
  system[tgid] = [...byTime.values()]
    .sort((a, b) => Date.parse(b.timestamp) - Date.parse(a.timestamp))
    .slice(0, 500);
}

export function mergeRecordings(data: RecordingsMap) {
  for (const [sys, channels] of Object.entries(data)) {
    for (const [id, records] of Object.entries(channels ?? {})) updateRecording(+sys, +id, records);
  }
}

export function channelClips(systemId: number, tgid: number): Clip[] {
  return (recordings[systemId]?.[tgid] ?? []) as Clip[];
}

export function updateTranscription(
  systemId: number,
  tgid: number,
  timestamp: string,
  correlationId: string,
  transcription: string,
) {
  const list = channelClips(systemId, tgid);
  const match =
    (correlationId && list.find((r) => r.correlation_id === correlationId)) ||
    list.find((r) => Date.parse(r.timestamp) === Date.parse(timestamp));
  if (match) match.transcription = transcription;
}

// Share the in-flight request with History. Only keep one recent selection
// per radio system, and leave the audio files untouched until a tap.
const preloads = new Map<number, { key: string; request: Promise<void>; expires: number }>();

export function preloadHistory(tuned: Record<number, number[]>, refresh = false) {
  return Promise.all(
    Object.entries(tuned).map(([system, tgids]) => {
      if (!tgids?.length) return;
      const sid = Number(system);
      const key = [...tgids].sort((a, b) => a - b).join(',');
      const cached = preloads.get(sid);
      if (cached?.key === key && (cached.expires === Infinity || (!refresh && cached.expires > Date.now()))) {
        return cached.request;
      }

      const request = fetchRecentRecordings(tgids, sid)
        .then((list) => {
          const grouped = new Map<number, Recording[]>();
          for (const r of list) {
            if (!r.tgid) continue;
            if (!grouped.has(r.tgid)) grouped.set(r.tgid, []);
            grouped.get(r.tgid)!.push(r);
          }
          for (const [tgid, records] of grouped) updateRecording(sid, tgid, records);
          if (preloads.get(sid)?.request === request) preloads.get(sid)!.expires = Date.now() + 30000;
        })
        .catch((error) => {
          if (preloads.get(sid)?.request === request) preloads.delete(sid);
          throw error;
        });
      preloads.set(sid, { key, request, expires: Infinity });
      return request;
    }),
  );
}
