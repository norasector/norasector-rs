import { speechFilter } from './clarity';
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
const clarityKey = 'norasector:speech-clarity';
let clarity = $state(localStorage.getItem(clarityKey) === '1');
let filter: AudioNode | undefined;
let liveInput: MediaStreamAudioSourceNode | undefined;
let replayInput: MediaElementAudioSourceNode | undefined;

export function setSpeechClarity(enabled: boolean) {
  clarity = enabled;
  if (enabled) getMeterContext();
  routeOutput();
  if (enabled) localStorage.setItem(clarityKey, '1');
  else localStorage.removeItem(clarityKey);
}

// A stream source ignores the native player's mute and playback controls.
// Connect it only while it owns output, never alongside the native voice.
function routeOutput() {
  const context = meterContext;
  liveInput?.disconnect();
  replayInput?.disconnect();
  let filteredLive = false;
  if (clarity && context?.state === 'running') {
    try {
      filter ??= speechFilter(context);
      if (!clip && wanted && !muted && !live.paused && live.srcObject instanceof MediaStream) {
        liveInput ??= context.createMediaStreamSource(live.srcObject);
        liveInput.connect(filter);
        filteredLive = true;
      } else if (clip && clipURL) {
        replayInput ??= context.createMediaElementSource(replay);
        replayInput.connect(filter);
      }
    } catch {
      // Web Audio is optional. A stream without an audio track can still arrive later.
      if (replayInput) replayInput.connect(context.destination);
    }
  } else if (context && replayInput) {
    // Once attached, a media element must use the context even in bypass.
    replayInput.connect(context.destination);
  }
  live.muted = muted || !!clip || filteredLive;
}

// Unlock Web Audio during a listening gesture. Live playback falls back to the native player.
export function getMeterContext() {
  try {
    if (!meterContext) {
      meterContext = new AudioContext();
      meterContext.onstatechange = routeOutput;
    }
    if (meterContext.state !== 'running') void meterContext.resume().catch(() => {});
    return meterContext;
  } catch {
    return undefined;
  }
}

function closeMeter() {
  if (meterContext) meterContext.onstatechange = null;
  liveInput?.disconnect();
  replayInput?.disconnect();
  liveInput = replayInput = filter = undefined;
  void meterContext?.close().catch(() => {});
  meterContext = undefined;
}

// Keep the live media clock and analyser running during a user pause.
function pauseLive() {
  muted = true;
  routeOutput();
}

export function getAudioState() {
  return {
    get speechClarity() {
      return clarity;
    },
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
  if (clarity) getMeterContext();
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

function createPlayer() {
  const el = new Audio();
  el.hidden = true;
  document.body.append(el);
  const current = () => el === (clip ? replay : live);
  el.onplaying = () => {
    if (el === live) routeOutput();
    if (current() && !el.paused) status = 'playing';
  };
  el.onpause = () => {
    if (el === live) routeOutput();
    if (current() && el.paused && !el.ended && (status === 'playing' || status === 'starting'))
      status = 'paused';
  };
  el.onerror = () => {
    if (current() && el.error) status = 'error';
  };
  el.onwaiting = () => {
    if (current() && !el.paused) status = 'starting';
  };
  return el;
}

function createReplay() {
  const replay = createPlayer();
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
  return replay;
}

export function mountAudio() {
  live = createPlayer();
  live.muted = muted;
  replay = createReplay();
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
  liveInput?.disconnect();
  liveInput = undefined;
  live.srcObject = stream;
  if (wanted && !clip) {
    if (stream) play(live);
    else status = 'starting';
  }
}

export function listen(enabled = true) {
  if (!enabled && !clip && !replayInput) closeMeter();
  else if (clarity || !matchMedia('(prefers-reduced-motion: reduce)').matches) getMeterContext();
  wanted = enabled;
  if (clip) return;
  if (!enabled) stop(live);
  else {
    muted = false;
    routeOutput();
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
  routeOutput();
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
    routeOutput();
  } catch {
    if (request.signal.aborted) return;
    // The browser can still play a cross-origin file it cannot expose to JS.
    // An attached Web Audio source would silence an opaque cross-origin URL.
    if (replayInput) {
      replayInput.disconnect();
      replayInput = undefined;
      replay.remove();
      replay = createReplay();
    }
    replay.src = item.file_url;
  }
  clipRequest = undefined;
  if (status === 'starting') play(replay);
}

export function playClips(items: Clip[]) {
  if (!items.length) return;
  if (clarity) getMeterContext();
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
  routeOutput();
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
