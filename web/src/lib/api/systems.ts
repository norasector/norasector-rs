import { apiFetch } from './client';
import type { System } from './types';

import { configurePresets, type ChannelPreset } from '../utils/channels';

interface Region {
  name: string;
  center: [number, number];
  zoom: number;
  layers: Record<number, string[]>;
  aliases?: Record<string, string>;
  incident_channels?: Record<string, Record<number, number[]>>;
  summary_labels?: Record<string, string>;
}

interface Catalog {
  region: Region & { presets: ChannelPreset[] };
  systems: number[];
}

export let region: Region;
export let primarySystem: number;
export let ALL_SYSTEM_IDS: string;

export async function configureRegion() {
  const data = await apiFetch<Catalog>(
    '/api/region', { cache: 'no-store', signal: AbortSignal.timeout(5000) },
  );
  if (!data.systems?.length || !data.region?.presets?.length) throw new Error('Empty region');
  region = data.region;
  primarySystem = data.systems[0];
  ALL_SYSTEM_IDS = data.systems.join(',');
  configurePresets(data.region.presets);
  document.title = 'NoraSector — ' + region.name;
}

export async function fetchSystems(ids: string): Promise<System[]> {
  return apiFetch<System[]>(`/systems/${ids}`);
}
