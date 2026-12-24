import { region } from '../../lib/api/systems';
import { getAppState } from '../../lib/state/app.svelte';
import { getActivityState } from '../../lib/state/activity.svelte';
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
