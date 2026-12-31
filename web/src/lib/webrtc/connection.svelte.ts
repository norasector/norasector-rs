import { postSdp, getIceServers } from '../api/sdp';
import { getAppState } from '../state/app.svelte';
import { getActivityState, currentSpeaker } from '../state/activity.svelte';
import { persistChannels } from '../state/channels.svelte';
import { updateRecording, updateTranscription } from '../state/recordings.svelte';
import { getIncidentsState } from '../state/incidents.svelte';
import { getSummaryState } from '../state/summary.svelte';
import { getAircraftState } from '../state/aircraft.svelte';
import { setLiveStream, updateLiveCalls } from './audio.svelte';
import { getChannelFallback } from '../utils/channels.svelte';
import type { DataChannelMessage, TuneMessage } from './types';
import type { ActivityItem } from '../api/types';

let pc = $state<RTCPeerConnection | null>(null);
let dataChannel = $state<RTCDataChannel | null>(null);
let incomingChannel: RTCDataChannel | null = null;
let activityTimer: ReturnType<typeof setTimeout> | undefined;
let lastRecovery = -Infinity;
let tryRelay = false;
let dcConnected = $state(false);
let audioReceiver = $state.raw<RTCRtpReceiver | null>(null);
let epoch = 0;
let channelsHaveBeenTuned = $state(false);
const holdKey = 'norasector:channel-hold-ms';
export const channelHoldOptions = [300, 500, 1000, 1500, 2000];
const savedHold = Number(localStorage.getItem(holdKey));
let channelHold = $state(channelHoldOptions.includes(savedHold) ? savedHold : 1000);

// Callbacks set by the app to handle modals/notifications
let onTooManyChannels: ((limit: number) => void) | null = null;
let onDefaultsTuned: (() => void) | null = null;
let pendingTune: TuneMessage | null = null;
// The tuner replies once per tune on its ordered control channel. A reply
// for a previous selection must not overwrite a newer pin or channel list.
let inFlight: { latest: TuneMessage; count: number } | null = null;

// Reconnection state
let reconnecting = false;
let disconnectTimer: ReturnType<typeof setTimeout> | null = null;
let handshakeTimer: ReturnType<typeof setTimeout> | undefined;
let cachedIceServers: RTCIceServer[] | undefined;
let refreshIceAt = 0;

// Callbacks the app registers to know about reconnects
let onReconnected: (() => void) | null = null;

export function getConnectionState() {
  return {
    get audioReceiver() { return audioReceiver; },
    get dcConnected() { return dcConnected; },
    get channelHold() { return channelHold; },
    get channelsHaveBeenTuned() { return channelsHaveBeenTuned; },
  };
}

export function setCallbacks(callbacks: {
  onTooManyChannels?: (limit: number) => void;
  onDefaultsTuned?: () => void;
  onReconnected?: () => void;
}) {
  onTooManyChannels = callbacks.onTooManyChannels || null;
  onDefaultsTuned = callbacks.onDefaultsTuned || null;
  onReconnected = callbacks.onReconnected || null;
}

export function setChannelHold(ms: number) {
  if (!channelHoldOptions.includes(ms) || channelHold === ms) return;
  channelHold = ms;
  localStorage.setItem(holdKey, String(ms));
  if (pendingTune) {
    pendingTune.hold_ms = ms;
  } else if (inFlight) {
    sendTune(inFlight.latest.tgids, inFlight.latest.priority);
  } else if (dcConnected) {
    const activity = getActivityState();
    sendTune(activity.tunedTgids, activity.priorityChannel);
  }
}

export function setPriority(channel: { system_id: number; tgid: number }) {
  const activity = getActivityState();
  activity.priorityChannel = channel;
  sendTune(activity.tunedTgids, channel);
}

export function sendTune(tgids: Record<number, number[]>, priority?: { system_id: number; tgid: number }) {
  const msg: TuneMessage = {
    type: 'tune_tgids',
    live_replay: true,
    hold_ms: channelHold,
    tgids,
    priority,
  };

  if (!dataChannel || dataChannel.readyState !== 'open') {
    pendingTune = msg;
    return;
  }

  inFlight = { latest: msg, count: (inFlight?.count ?? 0) + 1 };
  dataChannel.send(JSON.stringify(msg));
}

/**
 * Clean up the current connection and all associated state.
 * Safe to call multiple times.
 */
function cleanup() {
  inFlight = null;
  clearTimeout(handshakeTimer);
  clearTimeout(activityTimer);
  if (incomingChannel) {
    incomingChannel.onmessage = null;
    incomingChannel.onclose = null;
    incomingChannel.onerror = null;
    incomingChannel = null;
  }
  if (disconnectTimer) {
    clearTimeout(disconnectTimer);
    disconnectTimer = null;
  }

  if (pc) {
    // Remove handlers to prevent callbacks firing during teardown
    pc.oniceconnectionstatechange = null;
    pc.ontrack = null;
    pc.ondatachannel = null;
    try { pc.close(); } catch (_) { /* already closed */ }
    pc = null;
  }

  if (dataChannel) {
    dataChannel.onmessage = null;
    dataChannel.onopen = null;
    dataChannel.onclose = null;
    dataChannel.onerror = null;
    dataChannel = null;
  }

  dcConnected = false;

  audioReceiver = null;
  updateLiveCalls(null);
  setLiveStream(null);

  const activityState = getActivityState();
  activityState.activityItems = [];
  activityState.activeChannel = {};
}

function scheduleReconnect(reason: string) {
  if (reconnecting) return; // already reconnecting
  reconnecting = true;
  const ticket = ++epoch;

  const appState = getAppState();
  appState.connectionState = 'reconnecting';
  console.log('Scheduling reconnect:', reason);

  cleanup();

  // Small delay to avoid tight reconnect loops
  setTimeout(() => {
    if (epoch !== ticket) return;
    reconnecting = false;
    connect();
  }, 1000);
}

function createPeerConnection(iceServers?: RTCIceServer[]) {
  // NOTE: Do NOT capture getAppState()/getActivityState()/getIncidentsState() in
  // long-lived variables here. Vite HMR re-executes modules, creating fresh $state.
  // Closures holding old references would write to stale state the UI no longer reads.
  // Always call these getters at point of use inside callbacks.

  // An empty list from a local installation explicitly selects host-only ICE.
  const extraStun = import.meta.env.VITE_STUN_URL;
  const servers: RTCIceServer[] = iceServers
    ? [...(extraStun ? [{urls: extraStun}] : []), ...iceServers]
    : [{urls: extraStun || 'stun:stun.l.google.com:19302'}];
  // A failed handshake or stalled control stream gets one relay attempt.
  // If that fails, go back to normal ICE. Host-only installs always use all.
  const relay = tryRelay && servers.some(({ urls }) => [urls].flat().some(url => /^turns?:/.test(url)));
  tryRelay = false;
  const newPc = new RTCPeerConnection({
    iceServers: servers,
    iceTransportPolicy: relay ? 'relay' : 'all',
  });

  newPc.oniceconnectionstatechange = () => {
    const state = newPc.iceConnectionState;
    const app = getAppState();
    console.log('ICE state:', state);

    // Clear any pending disconnect timer on any state change
    if (disconnectTimer) {
      clearTimeout(disconnectTimer);
      disconnectTimer = null;
    }

    switch (state) {
      case 'connected':
      case 'completed':
        app.connectionState = 'connected';
        break;
      case 'checking':
        app.connectionState = 'connecting';
        break;
      case 'disconnected':
        // Transient — give ICE time to recover before forcing reconnect
        app.connectionState = 'reconnecting';
        disconnectTimer = setTimeout(() => {
          scheduleReconnect('ICE disconnected for 5s');
        }, 5000);
        break;
      case 'failed':
        tryRelay = !relay;
        scheduleReconnect('ICE failed');
        break;
      case 'closed':
        // Only reconnect if we didn't intentionally close
        if (app.connectionState !== 'disconnected') {
          scheduleReconnect('ICE closed unexpectedly');
        }
        break;
    }
  };

  newPc.addTransceiver('audio', { direction: 'recvonly' });

  newPc.ontrack = (event) => {
    if (newPc !== pc || event.track.kind !== 'audio') return;
    audioReceiver = event.receiver;
    setLiveStream(event.streams[0] ?? new MediaStream([event.track]));
    event.track.onended = () => {
      if (newPc === pc) scheduleReconnect('audio track ended');
    };
  };

  // Create outgoing datachannel — used for sending tunes to the server.
  // This also triggers the server to create its own datachannel back to us.
  dataChannel = newPc.createDataChannel('tune-and-now-playing');
  let separateIdentity = false;

  // The audio track and the incoming control channel can fail independently.
  // Even a quiet tuner sends two updates per second. Rate-limit retries so
  // repeated data stalls do not repeatedly interrupt otherwise healthy audio.
  function expectActivity() {
    clearTimeout(activityTimer);
    activityTimer = setTimeout(() => {
      if (newPc !== pc) return;
      if (document.hidden || performance.now() - lastRecovery < 60000) {
        expectActivity();
        return;
      }
      lastRecovery = performance.now();
      tryRelay = !relay;
      scheduleReconnect('missing tuner activity');
    }, 6000);
  }

  dataChannel.onopen = () => {
    if (newPc !== pc) return;
    expectActivity();
    clearTimeout(handshakeTimer);
    dcConnected = true;
    // Send any pending tune on the outgoing channel
    if (pendingTune && dataChannel) {
      const { tgids, priority } = pendingTune;
      pendingTune = null;
      sendTune(tgids, priority);
    }
  };

  dataChannel.onclose = () => {
    dcConnected = false;
    scheduleReconnect('outgoing datachannel closed');
  };

  dataChannel.onerror = () => {
    scheduleReconnect('outgoing datachannel error');
  };

  // Server's incoming datachannel — used for receiving activity/incidents/etc.
  newPc.ondatachannel = (event) => {
    if (newPc !== pc) return;
    const dc = event.channel;
    incomingChannel = dc;
    dc.binaryType = 'arraybuffer';

    dc.onclose = () => {
      if (newPc !== pc) return;
      console.warn('Incoming data channel closed');
      scheduleReconnect('incoming datachannel closed');
    };

    dc.onerror = (err) => {
      if (newPc !== pc) return;
      console.warn('Incoming data channel error', err);
      scheduleReconnect('incoming datachannel error');
    };

    dc.onmessage = receive;
  };

  dataChannel.onmessage = receive;
  dataChannel.binaryType = 'arraybuffer';
  function receive(e: MessageEvent) {
    if (newPc !== pc) return;
    const raw = typeof e.data === 'string' ? e.data : new TextDecoder().decode(e.data);
    const msg: DataChannelMessage = JSON.parse(raw);
    // Fetch fresh state references on every message to survive HMR
    const activity = getActivityState();
    const app = getAppState();

    switch (msg.type) {
      case 'now_playing':
      case 'activity': {
        if (msg.type === 'activity') {
          const items: ActivityItem[] = [];
          for (const system of Object.values(msg.activity ?? {})) {
            items.push(...Object.values(system));
          }
          activity.activityItems = items;
          activity.totalListeners = msg.total_listeners ?? 0;
          if (separateIdentity) break;
        } else {
          separateIdentity = true;
        }
        expectActivity();

        if (msg.replay) updateLiveCalls(msg.replay, dataChannel);
        const { active_system_id: system, active_tgid: tgid } = msg;
        const current = activity.activeChannel;
        if (system && tgid) {
          // Older tuners only publish speaker IDs in the shared activity snapshot.
          // An explicit zero from the audio frame means the speaker is unknown.
          const sourceId = msg.active_source_id ?? currentSpeaker(system, tgid);
          const priorityBroadcast = msg.priority_broadcast === true;
          if (current.tgid !== tgid || current.system_id !== system || current.sourceId !== sourceId
              || current.priorityBroadcast !== priorityBroadcast) {
            const replayId = priorityBroadcast
              ? msg.replay?.calls.find(c => c.system_id === system && c.tgid === tgid && c.live)?.id
              : undefined;
            activity.activeChannel = { ...getChannelFallback(app.systemByTGID, system, tgid), sourceId, priorityBroadcast, replayId };
          }
        } else if (current.tgid) {
          activity.activeChannel = {};
        }
        break;
      }
      case 'too_many_channels':
        if (!channelsHaveBeenTuned) {
          // Fall back to defaults handled by app
        }
        onTooManyChannels?.(msg.limit);
        break;
      case 'recordings_updated':
        updateRecording(msg.system_id, msg.tgid, msg.recordings);
        break;
      case 'transcription_updated':
        updateTranscription(msg.system_id, msg.tgid, msg.timestamp, msg.correlation_id, msg.transcription);
        break;
      case 'incidents_updated':
        if (activity.visible) {
          getIncidentsState().incidents = msg.incidents;
        }
        break;
      case 'summary_updated':
        if (activity.visible) {
          getSummaryState().summaries = msg.summaries;
        }
        break;
      case 'aircraft_updated':
        getAircraftState().aircraft = msg.aircraft;
        break;
      case 'active_channel':
      case 'channels_tuned':
        if (inFlight && --inFlight.count > 0) break;
        inFlight = null;
        channelsHaveBeenTuned = true;
        activity.tunedTgids = (msg.tgids ?? {}) as any;
        activity.priorityChannel = msg.priority ?? { system_id: 0, tgid: 0 };
        const priority = activity.priorityChannel;
        if (priority.tgid) localStorage.setItem('norasector:pin', priority.system_id + ':' + priority.tgid);
        else localStorage.removeItem('norasector:pin');
        persistChannels(activity.tunedTgids);
        break;
    }
  }

  return { peer: newPc, relay };
}

export async function connect() {
  const ticket = ++epoch;
  reconnecting = false;
  const appState = getAppState();

  // Check for API key in URL
  const qsKey = new URLSearchParams(window.location.search).get('apikey');
  if (qsKey) {
    appState.apiKey = qsKey;
  }

  // The API issues 24-hour TURN credentials. Refresh on reconnect without
  // interrupting an active listener or fetching credentials on every retry.
  if (!cachedIceServers || Date.now() >= refreshIceAt) {
    try {
      const servers = await getIceServers();
      if (ticket !== epoch) return;
      cachedIceServers = servers;
      refreshIceAt = Date.now() + 23 * 60 * 60 * 1000;
    } catch (err) {
      console.warn('Failed to fetch ICE servers, using defaults', err);
    }
  }

  if (ticket !== epoch) return;
  const wasAlreadyConnected = channelsHaveBeenTuned;
  appState.connectionState = 'connecting';

  const maxRetries = 20;
  for (let attempt = 0; attempt < maxRetries; attempt++) {
    if (ticket !== epoch) return;
    try {
      cleanup();
      const { peer, relay } = createPeerConnection(cachedIceServers);
      pc = peer;
      const offer = await peer.createOffer();
      await peer.setLocalDescription(offer);
      const answer = await postSdp(offer);
      await peer.setRemoteDescription(new RTCSessionDescription(answer));

      if (ticket !== epoch) return;
      // If this was a reconnect, notify the app so it can re-tune channels
      if (!dcConnected) {
        handshakeTimer = setTimeout(() => {
          if (peer !== pc || dcConnected) return;
          tryRelay = !relay;
          scheduleReconnect('data channel timeout');
        }, 15000);
      }
      if (wasAlreadyConnected) {
        onReconnected?.();
      }
      return;
    } catch (err) {
      if (ticket !== epoch) return;
      cleanup();
      if (attempt === maxRetries - 1) {
        console.error('WebRTC connection failed after retries', err);
        appState.connectionState = 'failed';
        return;
      }
      const delay = 1000 * Math.min(attempt + 1, 5);
      console.log(`Connection attempt ${attempt + 1} failed, retrying in ${delay}ms`);
      await new Promise((r) => setTimeout(r, delay));
    }
  }
}

export function disconnect() {
  epoch++;
  tryRelay = false;
  const appState = getAppState();
  appState.connectionState = 'disconnected';
  cleanup();
}
