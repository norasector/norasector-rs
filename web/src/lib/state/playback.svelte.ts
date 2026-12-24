/**
 * Module-level playback state that survives component remounts (e.g. mobile map toggle).
 */

// Playback UI state
let autoPlayNext = $state(true);
let waitingForNext = $state(false);
let wasPlaying = $state(false);
let savedTime = $state(0);
let activeSystemId = $state<number | null>(null);
let activeTgid = $state<number | null>(null);

export function resetPlaybackSession() {
  waitingForNext = false;
  wasPlaying = false;
  savedTime = 0;
  activeSystemId = null;
  activeTgid = null;
  placeholderWidthCache.clear();
}

export function getPlaybackState() {
  return {
    get autoPlayNext() { return autoPlayNext; },
    set autoPlayNext(v: boolean) { autoPlayNext = v; },
    get waitingForNext() { return waitingForNext; },
    set waitingForNext(v: boolean) { waitingForNext = v; },
    get wasPlaying() { return wasPlaying; },
    set wasPlaying(v: boolean) { wasPlaying = v; },
    get savedTime() { return savedTime; },
    set savedTime(v: number) { savedTime = v; },
    get activeSystemId() { return activeSystemId; },
    set activeSystemId(v: number | null) { activeSystemId = v; },
    get activeTgid() { return activeTgid; },
    set activeTgid(v: number | null) { activeTgid = v; },
  };
}

// Stable placeholder widths cache
const placeholderWidthCache = new Map<number, number[]>();

function placeholderLines(lengthMs: number): number {
  const secs = lengthMs / 1000;
  if (secs <= 5) return 1;
  if (secs <= 10) return 2;
  if (secs <= 20) return 3;
  return 4;
}

export function getPlaceholderWidths(seq: number, lengthMs: number): number[] {
  let widths = placeholderWidthCache.get(seq);
  if (!widths) {
    const lines = placeholderLines(lengthMs);
    widths = [];
    for (let i = 0; i < lines; i++) {
      const isLast = i === lines - 1;
      widths.push(isLast ? 45 + ((seq * 7 + i * 13) % 25) : 80 + ((seq * 11 + i * 17) % 15));
    }
    placeholderWidthCache.set(seq, widths);
  }
  return widths;
}
