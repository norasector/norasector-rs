import type { Recording } from '../api/types';

export type Clip = Recording & { system_id: number; tgid: number };
type Status = 'paused' | 'starting' | 'playing' | 'blocked' | 'error';

// Listening intent survives temporary interruptions, replay and ICE restarts.
// Muting affects output only, independently of playback and analysis.
let wanted = $state(false);
let muted = $state(false);
let status = $state<Status>('paused');
let clip = $state.raw<Clip | null>(null);
let position = $state(0);
let duration = $state(0);
let queue: Clip[] = [];
let clipData = $state.raw<Blob | null>(null);
let clipRequest: AbortController | undefined;
let clipURL: string | undefined;

function releaseClip() {
  clipRequest?.abort();
  clipRequest = undefined;
  if (clipURL) URL.revokeObjectURL(clipURL);
  clipURL = undefined;
  clipData = null;
}
let generation = 0;
let live: HTMLAudioElement;
let replay: HTMLAudioElement;
let meterContext: AudioContext | undefined;

// Unlock Web Audio during the listening gesture. Playback stays on the
// native element even when analysis is unavailable or suspended.
export function getMeterContext() {
  try {
    meterContext ??= new AudioContext();
    if (meterContext.state !== 'running') void meterContext.resume().catch(() => {});
    return meterContext;
  } catch {
    return undefined;
  }
}

function closeMeter() {
  void meterContext?.close().catch(() => {});
  meterContext = undefined;
}

// Keep the live media clock and analyser running during a user pause.
function pauseLive() {
  muted = true;
  live.muted = true;
}

export function getAudioState() {
  return {
    get status() {
      return !clip && muted ? 'paused' : status;
    },
    get clip() {
      return clip;
    },
    get clipData() {
      return clipData;
    },
    get replayTime() {
      return replay.currentTime;
    },
    get position() {
      return position;
    },
    get duration() {
      return duration;
    },
    get livePaused() {
      return muted || !wanted;
    },
    get userStartedListening() {
      return wanted;
    },
    get playDisabled() {
      return false;
    },
  };
}

function stop(el: HTMLAudioElement) {
  generation++;
  status = 'paused';
  el.pause();
}

function play(el: HTMLAudioElement) {
  const attempt = ++generation;
  status = 'starting';
  // Invoke synchronously in the tap handler. Waiting for Svelte to render a
  // new src or fetching history first can lose user activation on iOS.
  el.play()
    .then(() => {
      if (attempt === generation && !el.paused) status = 'playing';
    })
    .catch((error) => {
      if (attempt !== generation) return;
      status = error.name === 'NotAllowedError' ? 'blocked' : 'error';
    });
}

export function mountAudio() {
  live = new Audio();
  replay = new Audio();
  for (const el of [live, replay]) {
    el.muted = el === live && muted;
    el.hidden = true;
    document.body.append(el);
    const current = () => el === (clip ? replay : live);
    el.onplaying = () => {
      if (current() && !el.paused) status = 'playing';
    };
    el.onpause = () => {
      if (current() && el.paused && !el.ended && (status === 'playing' || status === 'starting'))
        status = 'paused';
    };
    el.onerror = () => {
      if (current() && el.error) status = 'error';
    };
    el.onwaiting = () => {
      if (current() && !el.paused) status = 'starting';
    };
  }
  replay.ontimeupdate = () => {
    position = replay.currentTime;
  };
  replay.ondurationchange = () => {
    if (Number.isFinite(replay.duration)) duration = replay.duration;
  };
  replay.onended = () => {
    if (!clip || !replay.ended) return;
    const next = queue.shift();
    if (next) startClip(next);
    else finishReplay();
  };
  function recover() {
    if (!document.hidden && wanted && !clip && live.srcObject && live.paused && status !== 'blocked')
      play(live);
  }
  // Headset and lock-screen controls must follow whichever source owns audio.
  const session = navigator.mediaSession;
  function mediaAction(action: 'play' | 'pause', handler: MediaSessionActionHandler | null) {
    try {
      session?.setActionHandler(action, handler);
    } catch {
      // Some mobile engines expose Media Session without all action handlers.
    }
  }
  mediaAction('pause', () => {
    if (clip) stop(replay);
    else pauseLive();
  });
  mediaAction('play', () => {
    if (clip && clipRequest) status = 'starting';
    else if (clip) play(replay);
    else listen();
  });
  document.addEventListener('visibilitychange', recover);
  window.addEventListener('pageshow', recover);
  return () => {
    closeMeter();
    releaseClip();
    mediaAction('pause', null);
    mediaAction('play', null);
    document.removeEventListener('visibilitychange', recover);
    window.removeEventListener('pageshow', recover);
    generation++;
    for (const el of [live, replay]) {
      el.pause();
      el.srcObject = null;
      el.removeAttribute('src');
      el.load();
      el.remove();
    }
  };
}

export function setLiveStream(stream: MediaStream | null) {
  if (!clip) stop(live);
  live.srcObject = stream;
  if (wanted && !clip) {
    if (stream) play(live);
    else status = 'starting';
  }
}

export function listen(enabled = true) {
  if (!enabled) closeMeter();
  else if (!matchMedia('(prefers-reduced-motion: reduce)').matches) getMeterContext();
  wanted = enabled;
  if (clip) return;
  if (!enabled) stop(live);
  else {
    muted = false;
    live.muted = false;
    if (!live.srcObject) status = 'starting';
    else if (live.paused || status === 'blocked' || status === 'error') play(live);
  }
}

async function startClip(item: Clip) {
  // Keep the live track flowing to the analyser while replay owns output.
  // This temporary mute is independent of the listener's pause setting.
  if (clip) stop(replay);
  else {
    generation++;
    live.muted = true;
  }
  releaseClip();
  clip = item;
  position = 0;
  duration = item.length_ms / 1000;
  status = 'starting';
  replay.removeAttribute('src');
  replay.load();
  const request = new AbortController();
  clipRequest = request;
  try {
    // Share one download. The native player reads a local URL while the
    // waveform decodes the same immutable bytes off the playback path.
    const url = new URL(item.file_url, location.href);
    // Use the existing bucket hostname for consistent CORS on public recordings.
    const { VITE_RECORDING_HOST, VITE_PLAYBACK_HOST } = import.meta.env;
    if (VITE_PLAYBACK_HOST && url.hostname === VITE_RECORDING_HOST && !url.search) {
      url.hostname = VITE_PLAYBACK_HOST;
    }
    const response = await fetch(url, { signal: request.signal });
    if (!response.ok) throw new Error('Recording unavailable');
    const data = await response.blob();
    if (request.signal.aborted) return;
    clipURL = URL.createObjectURL(data);
    clipData = data;
    replay.src = clipURL;
  } catch {
    if (request.signal.aborted) return;
    // The browser can still play a cross-origin file it cannot expose to JS.
    replay.src = item.file_url;
  }
  clipRequest = undefined;
  if (status === 'starting') play(replay);
}

export function playClips(items: Clip[]) {
  if (!items.length) return;
  queue = items.slice(1);
  startClip(items[0]);
}

export function finishReplay() {
  stop(replay);
  releaseClip();
  replay.removeAttribute('src');
  replay.load();
  queue = [];
  clip = null;
  live.muted = muted;
  if (wanted && live.srcObject) {
    if (meterContext && meterContext.state !== 'running') getMeterContext();
    // A mobile audio interruption or an ICE restart can still pause the track.
    if (live.paused) play(live);
    else status = 'playing';
  }
}

export function seek(seconds: number) {
  if (clip && replay.readyState) replay.currentTime = seconds;
}

export function togglePlay() {
  const playing = status === 'playing' || status === 'starting';
  if (!clip) {
    if (playing && !muted) pauseLive();
    else listen();
  } else if (playing) stop(replay);
  else if (clipRequest) status = 'starting';
  else if (status === 'error') startClip(clip);
  else play(replay);
}
