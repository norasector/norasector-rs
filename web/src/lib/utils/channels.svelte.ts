import { onDestroy } from 'svelte';
import type { ChannelInfo } from '../api/types';
import type { Incident } from '../api/types';

/** Return channel info from the system map, or a standard fallback for unknown channels */
export function getChannelFallback(
  sysMap: Record<number, Record<number, ChannelInfo>>,
  systemId: number,
  tgid: number,
): ChannelInfo {
  const info = sysMap[systemId]?.[tgid];
  if (info) return info;
  return {
    tgid,
    system_id: systemId,
    name: 'unknown (' + tgid + ')',
    department_name: 'unknown',
  };
}

/** Reactive clock that ticks every second. Use in Svelte 5 components. */
export function useNow(): { readonly now: number } {
  let now = $state(Date.now());
  const interval = setInterval(() => { now = Date.now(); }, 1000);
  onDestroy(() => clearInterval(interval));
  return {
    get now() { return now; },
  };
}

/** Compute seconds since an ISO timestamp */
export function ageSecs(now: number, isoTimestamp: string): number {
  return Math.floor((now - new Date(isoTimestamp).getTime()) / 1000);
}

/** Determine if an incident is "serious" (violence or 5+ units) */
export function isIncidentSerious(incident: Incident): boolean {
  return /violence/i.test(incident.type) || incident.units.length >= 5;
}
