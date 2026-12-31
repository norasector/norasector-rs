import { apiFetch } from '../api/client';
import { getActivityState } from './activity.svelte';

type Channel = { system_id: number; tgid: number };
type Patch = { system_id: number; supergroup: number; members: number[] };
type Marker = Channel & { age_ms: number; remaining_ms: number };
type Status = { patches: Patch[]; air_held: Marker[] };
let markers = $state.raw(new Map<string, { since: number; until: number }>());

export function heldSince(c: Channel, now: number) {
  const mark = markers.get(key(c));
  return mark && now < mark.until ? mark.since : undefined;
}
type Overview = { status: 'loading' | 'ready' | 'unavailable'; groups: Channel[][] };
let overview = $state.raw<Overview>({ status: 'unavailable', groups: [] });

export function patchOverview() {
  return overview;
}

// Keep one entry per announced patch for the menu and index it by member
// for the existing live labels. Both views use the same snapshot.
const groups = $derived.by(() => {
  const index = new Map<string, Channel[]>();
  for (const group of overview.groups) {
    for (const channel of group) index.set(key(channel), group);
  }
  return index;
});

function key(c: Channel) {
  return c.system_id + ':' + c.tgid;
}

export function patchPeers(c: Channel) {
  return groups.get(key(c))?.filter(peer => peer.tgid !== c.tgid) ?? [];
}

const activity = getActivityState();
const latest = $derived(new Map(activity.activityItems.map(item => [key(item), item])));

// Turbine forwards a supergroup call to each member, but a direct call on a
// member can be independent. Allow two 250 ms activity update intervals of skew.
export function liveGroup(c: Channel) {
  const member = key(c);
  const group = groups.get(member)?.[0];
  if (!group || group.tgid === c.tgid) return member;
  const a = latest.get(member);
  const b = latest.get(key(group));
  if (!a || !b || a.source_id !== b.source_id || Math.abs(a.last_seen_ms - b.last_seen_ms) > 500) return member;
  return key(group);
}

export function watchPatches() {
  markers = new Map();
  overview = { status: 'loading', groups: [] };
  let stopped = false;
  let timer: ReturnType<typeof setTimeout>;
  async function refresh() {
    try {
      const snapshot = await apiFetch<Patch[] | Status>('/api/patches?status=true', {
        cache: 'no-store', signal: AbortSignal.timeout(3500),
      });
      if (stopped) return;
      // Older APIs still return the bare list during a rolling upgrade.
      const { patches, air_held } = Array.isArray(snapshot) ? { patches: snapshot, air_held: [] } : snapshot;
      const now = Date.now();
      markers = new Map(air_held.map(m => [key(m), {
        since: now - m.age_ms,
        until: now + Math.min(23000, m.remaining_ms),
      }]));
      const groups = patches.map(({ system_id, supergroup, members }) =>
        [supergroup, ...members].map(tgid => ({ system_id, tgid })),
      );
      overview = { status: 'ready', groups };
    } catch {
      // Never keep advertising a link if status becomes unavailable.
      if (stopped) return;
      markers = new Map();
      overview = { status: 'unavailable', groups: [] };
    }
    timer = setTimeout(refresh, 4000);
  }
  void refresh();
  return () => {
    stopped = true;
    markers = new Map();
    clearTimeout(timer);
    overview = { status: 'unavailable', groups: [] };
  };
}
