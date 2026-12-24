import type { System, ChannelInfo } from '../api/types';

let apiKey = $state(import.meta.env.VITE_API_KEY || '');
let connectionState = $state<string>('disconnected');
let systems = $state<System[]>([]);

// Derived: systemByTGID maps system_id -> tgid -> ChannelInfo
let systemByTGID = $derived.by(() => {
  const map: Record<number, Record<number, ChannelInfo>> = {};
  for (const sys of systems) {
    map[sys.id] = {};
    for (const [deptName, dept] of Object.entries(sys.departments)) {
      for (const chan of dept.channels) {
        map[sys.id][chan.tgid] = {
          ...chan,
          department_name: deptName,
          system_id: sys.id,
        };
      }
    }
  }
  return map;
});

export function getAppState() {
  return {
    get apiKey() { return apiKey; },
    set apiKey(v: string) { apiKey = v; },
    get connectionState() { return connectionState; },
    set connectionState(v: string) { connectionState = v; },
    get systems() { return systems; },
    set systems(v: System[]) { systems = v; },
    get systemByTGID() { return systemByTGID; },
    get connected() { return connectionState === 'connected'; },
  };
}
