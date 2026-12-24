import { ALL_SYSTEM_IDS } from '../api/systems';
import { defaultTunedChannels, parseChannelLink, generateChannelLink } from '../utils/channels';

/**
 * Load tuned channels from URL params, localStorage, or defaults.
 * Returns { tgids, usedDefaults }
 */
export function loadInitialChannels(): { tgids: Record<number, number[]>; usedDefaults: boolean } {
  let tgids: Record<number, number[]> | null = null;
  let usedDefaults = false;

  // 1. Try URL params
  const params = new URLSearchParams(window.location.search);
  const channelsParam = params.get('channels');
  if (channelsParam) {
    try {
      tgids = parseChannelLink(channelsParam);
    } catch {
      // invalid, fall through
    }
  }

  // 2. Try localStorage
  if (!tgids) {
    const stored = localStorage.getItem('tunedChannels');
    if (stored && (!localStorage.getItem('norasector:systems') || localStorage.getItem('norasector:systems') === ALL_SYSTEM_IDS)) {
      try {
        tgids = JSON.parse(stored);
      } catch {
        // corrupted, fall through
      }
    }
  }

  // 3. Validate we have actual channels
  if (tgids) {
    let total = 0;
    for (const key of Object.keys(tgids)) {
      const arr = tgids[key as any];
      if (arr) total += arr.length;
    }
    if (total === 0) tgids = null;
  }

  // 4. Fall back to defaults
  if (!tgids) {
    tgids = { ...defaultTunedChannels };
    usedDefaults = true;
  }

  return { tgids, usedDefaults };
}

/** Persist tuned channels to localStorage */
export function persistChannels(tgids: Record<number, number[]>) {
  localStorage.setItem('norasector:systems', ALL_SYSTEM_IDS);
  localStorage.setItem('tunedChannels', JSON.stringify(tgids));
}

/** Generate a shareable URL for the current tuned channels */
export function getShareUrl(tgids: Record<number, number[]>): string {
  const link = generateChannelLink(tgids);
  if (!link) return '';
  let port = '';
  if (location.port !== '443' && location.port !== '') {
    port = ':' + location.port;
  }
  return location.protocol + '//' + location.hostname + port + location.pathname + '?channels=' + link;
}
