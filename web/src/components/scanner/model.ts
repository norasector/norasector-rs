import { region } from '../../lib/api/systems';
import type { Recording } from '../../lib/api/types';
import { citywideDispatch } from '../../lib/site';
import { getAppState } from '../../lib/state/app.svelte';
import { getActivityState, type Broadcast } from '../../lib/state/activity.svelte';
import { getChannelFallback, ageSecs } from '../../lib/utils/channels.svelte';
import { formatTimeDiff } from '../../lib/utils/format';
import { channelClips } from '../../lib/state/recordings.svelte';
import { getAudioState, playClips, togglePlay, type Clip } from '../../lib/webrtc/audio.svelte';

export type Channel = { system_id: number; tgid: number };
export function id(c: Channel) {
  return c.system_id + ':' + c.tgid;
}
export function channelName(c: Channel) {
  const info = getChannelFallback(getAppState().systemByTGID, c.system_id, c.tgid);
  return region.aliases?.[id(c)] ?? info.name;
}

// The live message precedes the upload, so it has no recording ID. Match a
// marked speaker on this channel, including alerts inside older merged clips.
export function findBroadcast<T extends Recording>(clips: T[], target: Broadcast) {
  let closest: T | undefined;
  let distance = Infinity;
  for (const clip of clips) {
    // Older channel responses carry IDs only on the enclosing map.
    if (!clip.file_url || (clip.system_id != null && clip.system_id !== target.system_id) ||
        (clip.tgid != null && clip.tgid !== target.tgid)) continue;
    const heard = target.heardAt - Date.parse(clip.timestamp);
    for (const [index, speaker] of (clip.speakers ?? []).entries()) {
      if (speaker.priority_broadcast !== true) continue;
      const start = (speaker.pos ?? 0) * 1000;
      const next = clip.speakers?.[index + 1];
      const end = next ? next.pos * 1000 : clip.length_ms;
      // Allow for tone confirmation and stream delay, or joining mid-call.
      if (heard < start - 2000 || heard > end + 5000) continue;
      if (Math.abs(heard - start) < distance) {
        closest = clip;
        distance = Math.abs(heard - start);
      }
    }
  }
  return closest;
}

// Use the patch at the time of the alert. A later speaker, or a patch
// that happens to be active during replay, can belong to another channel.
export function broadcastLabel(clip: Clip) {
  const alerts = clip.speakers?.filter(s => s.priority_broadcast === true);
  if (!alerts?.length) return;
  const fallback = { title: 'Priority broadcast', origin: undefined };
  const dispatch = citywideDispatch?.[clip.system_id];
  const first = alerts[0].broadcast_patch;
  if (!Array.isArray(dispatch) || dispatch.length < 2 || !first ||
      !dispatch.includes(clip.tgid) || !dispatch.includes(first.origin)) return fallback;
  for (const { broadcast_patch: patch } of alerts) {
    if (patch?.origin !== first.origin || !Array.isArray(patch.members) ||
        !dispatch.every(tg => tg === patch.origin || patch.members.includes(tg))) return fallback;
  }
  const channel = { system_id: clip.system_id, tgid: first.origin };
  if (!getAppState().systemByTGID[channel.system_id]?.[channel.tgid]) return fallback;
  return { title: 'Citywide priority broadcast', origin: channelName(channel) };
}

export function channels() {
  return Object.entries(getActivityState().tunedTgids).flatMap(([sys, tgids]) =>
    (tgids ?? []).map((tgid) => ({ system_id: +sys, tgid })),
  );
}

export function recent(c: Channel) {
  return channelClips(c.system_id, c.tgid);
}

export function age(now: number, r: Clip) {
  return formatTimeDiff(Math.max(0, ageSecs(now, r.timestamp)));
}

export function duration(seconds: number) {
  return Math.floor(seconds / 60) + ':' + String(Math.floor(seconds % 60)).padStart(2, '0');
}

export function transcript(now: number, r: Clip) {
  return r.transcription?.trim() || (ageSecs(now, r.timestamp) < 90 ? 'No transcript yet' : 'Audio only');
}

export function play(r: Clip) {
  const current = getAudioState().clip;
  if (current?.file_url === r.file_url) togglePlay();
  else playClips([r]);
}
