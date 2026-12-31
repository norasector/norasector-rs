import { speechFilter } from './clarity';
import { initialVolume, liveLeveler, maxVolume, playbackVolume } from './volume';
import type { Recording } from '../api/types';
import type { ReplayState, Transmission } from './types';

export type Clip = Recording & { system_id: number; tgid: number };
type Status = 'paused' | 'starting' | 'playing' | 'blocked' | 'error';

// Listening intent survives temporary interruptions, replay and ICE restarts.
// Muting affects output only, independently of playback and analysis.
let wanted = $state(false);
let muted = $state(false);
let status = $state<Status>('paused');
let clip = $state.raw<Clip | null>(null);
let transmissions = $state.raw<Transmission[]>([]);
// Keep one start per channel after the tuner drops the call from its short
// replay window. Replaying a call or receiving an old snapshot can't bump it.
const lastCallStarts = $state<Record<string, number>>({});
let rewind = $state.raw<ReplayState['playing']>(null);
let rewindControl: RTCDataChannel | null = null;
let request = 0;
let restorePause = false;
let switching = $state(false);
let handoff: GainNode | undefined;
let leveler: ReturnType<typeof liveLeveler> | undefined;
let handoffTimeout: ReturnType<typeof setTimeout> | undefined;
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
const volumeKey = 'norasector:volume-v2';
const oldVolumeKey = 'norasector:volume';
let volume = $state(initialVolume(localStorage.getItem(volumeKey), localStorage.getItem(oldVolumeKey)));
let output: ReturnType<typeof playbackVolume> | undefined;
let processed = $state(false);
let filter: AudioNode | undefined;
let liveInput: MediaStreamAudioSourceNode | undefined;
let replayInput: MediaElementAudioSourceNode | undefined;

function needsProcessing() {
  return volume > 0 && (clarity || volume !== 100);
}

export function setVolume(percent: number) {
  if (!Number.isFinite(percent)) return;
  const wasBoosted = volume > 100;
  volume = Math.max(0, Math.min(maxVolume, Math.round(percent)));
  if (needsProcessing()) getMeterContext();
  // Reconnect only when switching the live leveler in or out of the path.
  const changeLiveRoute = !clip && wasBoosted !== (volume > 100);
  if (!changeLiveRoute && processed && output && needsProcessing() && meterContext?.state === 'running') {
    output.setLevel(volume);
    if (!clip && volume > 100) leveler?.setLevel(volume);
  } else routeOutput();
  if (volume === 100) localStorage.removeItem(volumeKey);
  else localStorage.setItem(volumeKey, String(volume));
  localStorage.removeItem(oldVolumeKey);
}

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
  handoff?.disconnect();
  replayInput?.disconnect();
  processed = false;
  if ((needsProcessing() || (volume && !clip && (switching || rewind))) && context?.state === 'running') {
    try {
      output ??= playbackVolume(context, volume);
      output.setLevel(volume);
      if (clarity) filter ??= speechFilter(context, output.input);
      const target = clarity && filter ? filter : output.input;
      if (!clip && wanted && !muted && !live.paused && live.srcObject instanceof MediaStream) {
        liveInput ??= context.createMediaStreamSource(live.srcObject);
        handoff ??= context.createGain();
        handoff.gain.setTargetAtTime(switching ? 0.04 : 1, context.currentTime, 0.01);
        if (volume > 100 && typeof context.createIIRFilter === 'function') {
          try {
            leveler ??= liveLeveler(context, handoff);
            leveler.setLevel(volume);
          } catch {
            // Keep the regular boost on engines without a working detector.
            leveler = undefined;
          }
        }
        liveInput.connect(volume > 100 && leveler ? leveler.input : handoff);
        handoff.connect(target);
        processed = true;
      } else if (clip && clipURL) {
        replayInput ??= context.createMediaElementSource(replay);
        replayInput.connect(target);
        processed = true;
      }
    } catch {
      // Web Audio is optional. A stream without an audio track can still arrive later.
    }
  }
  if (!processed && context && replayInput) {
    // Once attached, a media element must use the context even in bypass.
    replayInput.connect(context.destination);
  }
  // Native playback supports attenuation only. Keep mute independent of pause.
  const nativeLevel = processed ? 1 : Math.min(1, volume / 100);
  live.volume = switching && !processed ? nativeLevel * 0.04 : nativeLevel;
  replay.volume = nativeLevel;
  live.muted = muted || !!clip || volume === 0 || processed;
  replay.muted = volume === 0;
}

// Live and replay share one WebRTC track. Duck the old voice on tap and
// bring the new voice up on the matching tuner acknowledgment. This gain
// is independent of the listener's volume, mute and speech-clarity settings.
function beginHandoff() {
  switching = true;
  clearTimeout(handoffTimeout);
  handoffTimeout = setTimeout(finishHandoff, 1200);
}

function finishHandoff() {
  if (!switching) return;
  clearTimeout(handoffTimeout);
  switching = false;
  if (processed && handoff && meterContext && !clip) {
    handoff.gain.setTargetAtTime(1, meterContext.currentTime, 0.012);
    if (!rewind && !needsProcessing()) {
      // Once the fade finishes, hand plain live playback back to the
      // native element for lock-screen listening. A new tap cancels this.
      handoffTimeout = setTimeout(() => {
        if (!clip && !rewind && !needsProcessing() && processed) routeOutput();
      }, 80);
    }
  } else if (!clip) {
    live.volume = Math.min(1, volume / 100);
  }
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
  clearTimeout(handoffTimeout);
  switching = false;
  handoff?.disconnect();
  handoff = undefined;
  leveler = undefined;
  if (meterContext) meterContext.onstatechange = null;
  liveInput?.disconnect();
  replayInput?.disconnect();
  liveInput = replayInput = filter = undefined;
  output = undefined;
  processed = false;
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
    get transmissions() { return transmissions; },
    get lastCallStarts() { return lastCallStarts; },
    get rewind() { return rewind; },
    get switching() { return switching; },
    get returnPaused() { return rewind ? restorePause : muted || !wanted; },
    get volume() {
      return volume;
    },
    get boostUnavailable() {
      return volume > 100 && !processed && status === 'playing' && (!!clip || !muted);
    },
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
  if (needsProcessing()) getMeterContext();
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
  replay = createReplay();
  routeOutput();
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
  else if (needsProcessing() || !matchMedia('(prefers-reduced-motion: reduce)').matches) getMeterContext();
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

// The tuner feeds the existing WebRTC track from a private cursor. Only
// accept acknowledgments for our latest tap, including when a clip saves
// or a different channel starts while the previous rewind is in flight.
export function updateLiveCalls(state: ReplayState | null, control: RTCDataChannel | null = null) {
  rewindControl = control;
  transmissions = state?.calls ?? [];
  for (const call of transmissions) {
    const key = call.system_id + ':' + call.tgid;
    if (call.start_ms > (lastCallStarts[key] ?? 0)) lastCallStarts[key] = call.start_ms;
  }
  if (state && state.request !== request) return;
  if (!state || rewind || !state.playing) finishHandoff();
  if (!rewind) return;
  if (state?.playing?.id === rewind.id) rewind = state.playing;
  else endRewind(false);
}

function endRewind(notify = true, returningToLive = true) {
  if (!rewind) return;
  rewind = null;
  if (notify && rewindControl?.readyState === 'open') {
    if (returningToLive && !restorePause) beginHandoff();
    else finishHandoff();
    rewindControl.send(JSON.stringify({ type: 'go_live' }));
  }
  muted = restorePause;
  routeOutput();
}

export function replayTransmission(call: Transmission) {
  if (rewindControl?.readyState !== 'open') return;
  if (!rewind) restorePause = muted || !wanted;
  if (clip) finishReplay();
  beginHandoff();
  getMeterContext();
  listen();
  request = (request + 1) >>> 0;
  rewind = { ...call, position_ms: 0, paused: false };
  const { system_id, tgid, id } = call;
  rewindControl.send(JSON.stringify({ type: 'replay_live', channel: { system_id, tgid }, id, request }));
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
    routeOutput();
  }
  clipRequest = undefined;
  if (status === 'starting') play(replay);
}

export function playClips(items: Clip[]) {
  if (!items.length) return;
  endRewind(true, false);
  if (needsProcessing()) getMeterContext();
  queue = items.slice(1);
  startClip(items[0]);
}

export function finishReplay() {
  if (rewind) return endRewind();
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
  if (rewind && rewindControl?.readyState === 'open') {
    const paused = playing && !muted;
    rewindControl.send(JSON.stringify({ type: 'pause_replay', paused }));
    if (paused) pauseLive();
    else listen();
    return;
  }
  if (!clip) {
    if (playing && !muted) pauseLive();
    else listen();
  } else if (playing) stop(replay);
  else if (clipRequest) status = 'starting';
  else if (status === 'error') startClip(clip);
  else play(replay);
}
