import type { ActivityItem, ChannelInfo } from '../api/types';

let activityItems = $state<ActivityItem[]>([]);
type LiveChannel = Partial<ChannelInfo> & { sourceId?: number; priorityBroadcast?: boolean; replayId?: string };
export type Broadcast = { system_id: number; tgid: number; heardAt: number; replayId?: string };
let activeChannel = $state<LiveChannel>({});
let lastBroadcast = $state.raw<Broadcast>();
let tunedTgids = $state<Record<number, number[]>>({});
let priorityChannel = $state<{ system_id: number; tgid: number }>({ system_id: 0, tgid: 0 });
let totalListeners = $state(0);
let visible = $state(true);

// Anchor relative server ages to local time once. Retain the most recent
// observation when a channel drops out of the tuner's short activity window.
let seeded = $state(false);
const lastSeen = $state<Record<string, number>>({});
const timestamps = new Map<string, string>();

// Radio timestamps can drift several seconds behind the audio. An advancing
// timestamp in consecutive snapshots is evidence of continued transmission.
// Repeated snapshots of a finished call must never extend its indicator.
const transmissionWindowMs = 1200;
let progress = $state.raw<Record<string, { ts?: string; at: number; source?: number }>>({});
function trackTransmissions(items: ActivityItem[]) {
  const now = Date.now();
  const next: typeof progress = {};
  for (const item of items) {
    const key = `${item.system_id}:${item.tgid}`;
    const previous = progress[key];
    const delta = item.ts && previous?.ts ? Date.parse(item.ts) - Date.parse(previous.ts) : 0;
    if (delta < 0) {
      next[key] = previous;
      continue;
    }
    // A reply can carry the same coarse timestamp as the previous radio.
    // Count a source transition even while the timestamp is unchanged.
    const changed = previous && item.source_id && item.source_id !== previous.source;
    const advanced = delta > 0 || changed;
    const fresh = item.last_seen_ms < transmissionWindowMs && (!item.ts || !previous?.ts);
    next[key] = {
      ts: item.ts,
      source: item.source_id,
      at: advanced || fresh ? now : previous?.at ?? 0,
    };
  }
  progress = next;
}

export function isSpeaking(system: number, tgid: number, now: number): boolean {
  const last = progress[`${system}:${tgid}`];
  return !!last && now - last.at < transmissionWindowMs;
}

// Older tuners supply the radio ID in a separate, sometimes delayed snapshot.
// Give the first update a little more leeway on the confirmed audio channel.
export function currentSpeaker(system: number, tgid: number): number | undefined {
  const key = `${system}:${tgid}`;
  const last = progress[key];
  if (!last || last.at === -Infinity) return;
  if (isSpeaking(system, tgid, Date.now()) || Date.now() - lastSeen[key] < 1800) return last.source;
}

function observe(items: ActivityItem[], live: boolean) {
  const now = Date.now();
  for (const item of items) {
    const key = `${item.system_id}:${item.tgid}`;
    if (!live && timestamps.has(key)) continue;
    const previous = timestamps.get(key);
    if (item.ts && previous && Date.parse(item.ts) <= Date.parse(previous)) continue;
    if (live) timestamps.set(key, item.ts ?? '');
    lastSeen[key] = now - Math.max(0, item.last_seen_ms);
  }
}

// Track page visibility
if (typeof document !== 'undefined') {
  document.addEventListener('visibilitychange', () => {
    visible = document.visibilityState === 'visible';
  });
}

export function getActivityState() {
  return {
    get activityItems() { return activityItems; },
    set activityItems(v: ActivityItem[]) {
      trackTransmissions(v);
      observe(v, true);
      activityItems = v;
    },
    get activeChannel() { return activeChannel; },
    get lastBroadcast() { return lastBroadcast; },
    set activeChannel(v: LiveChannel) {
      // A tuner stop is definitive. Do not relabel the finished call as
      // concurrent while its final snapshot is still within the window.
      if (!v.tgid && activeChannel.tgid) {
        const key = `${activeChannel.system_id}:${activeChannel.tgid}`;
        const last = progress[key];
        if (last) progress = { ...progress, [key]: { ...last, at: -Infinity } };
      }
      // Remember when the alert was first heard, even if its speaker ID changes.
      if (v.priorityBroadcast && v.system_id && v.tgid &&
          (!activeChannel.priorityBroadcast || v.system_id !== activeChannel.system_id || v.tgid !== activeChannel.tgid)) {
        lastBroadcast = { system_id: v.system_id, tgid: v.tgid, heardAt: Date.now(), replayId: v.replayId };
      }
      activeChannel = v;
    },
    get isTransmitting() { return !!activeChannel.tgid; },
    get tunedTgids() { return tunedTgids; },
    set tunedTgids(v: Record<number, number[]>) { tunedTgids = v; },
    get priorityChannel() { return priorityChannel; },
    set priorityChannel(v: { system_id: number; tgid: number }) { priorityChannel = v; },
    get totalListeners() { return totalListeners; },
    set totalListeners(v: number) { totalListeners = v; },
    get visible() { return visible; },
  };
}

export function isTuned(sysId: number, tgid: number): boolean {
  const tgids = tunedTgids[sysId];
  if (!tgids) return false;
  return tgids.includes(tgid);
}

export function hasSeededLastSeen(): boolean {
  return seeded;
}

export function seedLastSeen(entries: ActivityItem[]) {
  observe(entries, false);
  // An empty response still confirms the activity window. A failed request doesn't.
  seeded = true;
}

export function getLastSeenMs(sysId: number, tgid: number, now: number): number | null {
  const seen = lastSeen[`${sysId}:${tgid}`];
  return seen === undefined ? null : Math.max(0, now - seen);
}
