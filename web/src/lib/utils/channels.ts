export let defaultTunedChannels: Record<number, number[]> = {};

export interface ChannelPreset {
  name: string;
  label: string;
  description: string;
  /** Optional caveat shown beneath the preset in the region pickers. */
  note?: string;
  tgids: Record<number, number[]>;
}

export let channelPresets: ChannelPreset[] = [];

export function configurePresets(presets: ChannelPreset[]) {
  channelPresets = presets;
  defaultTunedChannels = presets[0].tgids;
}

export function generateChannelLink(tunedChannels: Record<number, number[]> | null): string {
  if (!tunedChannels) return '';
  let ret = '';
  for (const systemId of Object.keys(tunedChannels)) {
    const channels = tunedChannels[systemId as any];
    if (!channels || channels.length === 0) continue;
    ret += 's' + systemId;
    [...channels].sort((a, b) => a - b).forEach((tgid) => {
      ret += 'c' + tgid;
    });
  }
  return ret;
}

export function parseChannelLink(querystring: string): Record<number, number[]> {
  const ret: Record<number, number[]> = {};
  const systems = querystring.split('s');
  let numChans = 0;

  for (let i = 1; i < systems.length; i++) {
    const tgids = systems[i].split('c');
    const sysId = parseInt(tgids[0]);
    ret[sysId] = [];
    for (let j = 1; j < tgids.length; j++) {
      ret[sysId].push(parseInt(tgids[j]));
      numChans++;
    }
  }

  if (numChans === 0) {
    throw new Error('parsed no channels');
  }

  return ret;
}
