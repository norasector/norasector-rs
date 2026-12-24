<script lang="ts">
  import ScannerLayout from './components/layout/ScannerLayout.svelte';
  import Scanner from './components/Scanner.svelte';
  import { mountAudio, listen } from './lib/webrtc/audio.svelte';
  import { mergeRecordings, preloadHistory } from './lib/state/recordings.svelte';
  import { onMount } from 'svelte';
  import LandingPage from './components/onboarding/LandingPage.svelte';
  import RegionPickerModal from './components/onboarding/RegionPickerModal.svelte';
  import Modal from './components/shared/Modal.svelte';
  import Toast from './components/shared/Toast.svelte';
  import SpeakerReviewPage from './components/talkers/SpeakerReviewPage.svelte';
  import { getAppState } from './lib/state/app.svelte';
  import { getActivityState } from './lib/state/activity.svelte';
  import { getIncidentsState } from './lib/state/incidents.svelte';
  import { getSummaryState } from './lib/state/summary.svelte';
  import { connect, disconnect, sendTune, setPriority, setCallbacks, getConnectionState } from './lib/webrtc/connection.svelte';
  import { fetchSystems, ALL_SYSTEM_IDS, region } from './lib/api/systems';
  import { fetchIncidents } from './lib/api/incidents';
  import { fetchAircraft, fetchAircraftTrails } from './lib/api/aircraft';
  import { getAircraftState } from './lib/state/aircraft.svelte';
  import { fetchSummary } from './lib/api/summary';
  import { fetchRecordings } from './lib/api/recordings';
  import { fetchLastSeen } from './lib/api/activity';
  import { seedLastSeen } from './lib/state/activity.svelte';
  import { loadInitialChannels, persistChannels } from './lib/state/channels.svelte';
  import { generateChannelLink, defaultTunedChannels } from './lib/utils/channels';
  import { isIncidentSerious } from './lib/utils/channels.svelte';
  import type { Incident } from './lib/api/types';

  // Route check — standalone pages bypass the main app
  const isSpeakerReview = window.location.pathname === '/speakerReview';

  const appState = getAppState();
  const activityState = getActivityState();
  const incidentsState = getIncidentsState();
  const summaryState = getSummaryState();
  const wide = window.matchMedia('(min-width: 800px)');
  let desktop = $state(wide.matches);
  let scanner = $state<Scanner>();
  let failedHistory = $state(false);
  const connectionState = getConnectionState();

  let showLanding = $state(false);
  let showAbout = $state(false);
  let showSupport = $state(false);
  let showRegionPicker = $state(false);
  let showTooMany = $state(false);
  let channelLimit = $state(0);
  let wasConnected = $state(false);

  // Toast notifications for new incidents
  let toastIncidents = $state<Array<Incident & { serious?: boolean }>>([]);

  // Suppress toasts on initial incident load.
  let lastKnownIncidentIds: Set<string> = new Set();

  function setupCallbacks() {
    setCallbacks({
      onTooManyChannels: (limit) => {
        if (!connectionState.channelsHaveBeenTuned) {
          sendTune(defaultTunedChannels);
        } else {
          channelLimit = limit;
          showTooMany = true;
        }
      },
      onReconnected: () => {
        const tgids = activityState.tunedTgids;
        const priority = activityState.priorityChannel;
        sendTune(tgids, priority);
        refreshRecordings();
      },
    });
  }

  onMount(() => {
    if (isSpeakerReview) return; // standalone page handles its own data

    // Load system data and incidents immediately, regardless of WebRTC state
    loadSystemData();
    pollIncidents();
    pollSummary();
    loadLastSeen();
    const release = mountAudio();
    // A WebRTC update can be missed during a retune or a mobile network
    // interruption. Reconcile just the five shortcuts, without loading audio.
    const reconcile = setInterval(() => {
      if (!document.hidden && connectionState.dcConnected) {
        const link = generateChannelLink(activityState.tunedTgids);
        if (link) syncShortcuts(link, true);
      }
    }, 15000);
    const resize = () => { desktop = wide.matches; };
    wide.addEventListener('change', resize);
    pollAircraft();

    // Refresh summaries when tab regains focus
    document.addEventListener('visibilitychange', onVisibilityChange);

    if (localStorage.getItem('norasector:auto-connect')) {
      // Return visitor with auto-connect — connect immediately
      setupCallbacks();
      listen();
      connect();
    } else {
      // First visit or no auto-connect — show landing page, don't connect yet
      showLanding = true;
    }
    return () => {
      document.removeEventListener('visibilitychange', onVisibilityChange);
      wide.removeEventListener('change', resize);
      disconnect();
      clearInterval(reconcile);
      release();
    };
  });

  // When connected and data channel ready
  let initialSelection: Record<number, number[]> | undefined;
  $effect(() => {
    if (appState.connected && connectionState.dcConnected && !wasConnected) {
      wasConnected = true;

      const tgids = initialSelection ?? loadInitialChannels().tgids;
      activityState.tunedTgids = tgids;
      const [system_id, tgid] = (localStorage.getItem('norasector:pin') || '').split(':').map(Number);
      sendTune(tgids, tgids[system_id]?.includes(tgid) ? { system_id, tgid } : undefined);
    }
  });

  // Fetch recordings when tuned channels change
  let lastChannelString = '';
  $effect(() => {
    const tgids = activityState.tunedTgids;
    const link = generateChannelLink(tgids);
    if (link !== lastChannelString) {
      lastChannelString = link;
      if (link) loadRecordings(link);
    }
  });

  // Detect new incidents for toast notifications
  $effect(() => {
    const incidents = incidentsState.incidents;
    if (lastKnownIncidentIds.size === 0) {
      // First load, no notifications
      lastKnownIncidentIds = new Set(incidents.map((i) => i.incident_id));
      return;
    }

    const newOnes = incidents.filter((i) => !lastKnownIncidentIds.has(i.incident_id));
    if (newOnes.length > 0) {
      const enriched = newOnes
        .map((i) => ({
          ...i,
          serious: isIncidentSerious(i),
        }))
        .sort((a, b) => b.units.length - a.units.length)
        .slice(0, 3);
      toastIncidents = enriched;
      lastKnownIncidentIds = new Set(incidents.map((i) => i.incident_id));
    }
  });

  async function loadSystemData() {
    try {
      const systems = await fetchSystems(ALL_SYSTEM_IDS);
      appState.systems = systems;
    } catch (e) {
      console.error('Failed to load systems', e);
    }
  }

  let trailsSeeded = false;
  async function pollAircraft() {
    try {
      const ac = await fetchAircraft();
      if (!trailsSeeded) {
        trailsSeeded = true;
        try {
          const trails = await fetchAircraftTrails();
          getAircraftState().seedTrails(trails);
        } catch {}
      }
      getAircraftState().aircraft = ac;
    } catch (e) {
      console.error('Failed to load aircraft', e);
    }
  }

  async function pollIncidents() {
    try {
      const incidents = await fetchIncidents();
      incidentsState.incidents = incidents;
    } catch (e) {
      console.error('Failed to load incidents', e);
    }
  }

  function onVisibilityChange() {
    if (document.visibilityState === 'visible') {
      pollSummary();
      pollIncidents();
      refreshRecordings();
    }
  }

  async function pollSummary() {
    try {
      const summaries = await fetchSummary();
      summaryState.summaries = summaries;
    } catch (e) {
      console.error('Failed to load summary', e);
    }
  }

  async function loadLastSeen() {
    try {
      const entries = await fetchLastSeen();
      seedLastSeen(entries);
    } catch (e) {
      console.error('Failed to load last seen', e);
    }
  }

  function refreshRecordings() {
    const link = generateChannelLink(activityState.tunedTgids);
    if (link) loadRecordings(link);
  }

  async function loadRecordings(channelPath: string) {
    // Keep the five live shortcuts independent of the larger transcript query.
    preloadHistory(activityState.tunedTgids, true).catch(error =>
      console.warn('Could not preload recent transcripts', error)
    );
    await syncShortcuts(channelPath);
  }

  const fetching = new Set<string>();
  async function syncShortcuts(channelPath: string, background = false) {
    if (fetching.has(channelPath)) return;
    fetching.add(channelPath);
    try {
      const recs = await fetchRecordings(channelPath);
      mergeRecordings(recs);
      if (channelPath === lastChannelString) failedHistory = false;
    } catch (e) {
      if (!background && channelPath === lastChannelString) failedHistory = true;
      console.warn('Could not refresh recording shortcuts', e);
    } finally {
      fetching.delete(channelPath);
    }
  }

  function tuneChannel(detail: { system_id: number; tgid: number; addOnly: boolean; priority?: { system_id: number; tgid: number } }) {
    const tgids = { ...activityState.tunedTgids };
    const sysId = detail.system_id;
    const tgid = detail.tgid;

    if (sysId > 0 && tgid > 0) {
      let cur = tgids[sysId] ? [...tgids[sysId]] : [];
      if (cur.includes(tgid)) {
        if (!detail.addOnly) {
          cur = cur.filter((x) => x !== tgid);
        }
      } else {
        cur.push(tgid);
      }
      tgids[sysId] = cur;
    }

    const current = detail.priority || activityState.priorityChannel;
    const priority = tgids[current.system_id]?.includes(current.tgid) ? current : { system_id: 0, tgid: 0 };
    // Optimistically update UI before server round-trip
    activityState.tunedTgids = tgids;
    activityState.priorityChannel = priority;
    sendTune(tgids, priority);
  }

  function openHistory(channel: {system_id: number; tgid: number}, incident?: Incident) {
    scanner?.openHistory(channel, incident);
  }

  function dismissToast(id: string) {
    toastIncidents = toastIncidents.filter((i) => i.incident_id !== id);
  }
</script>

{#if isSpeakerReview}
  <SpeakerReviewPage />
{:else}
<div class="h-full flex flex-col bg-[#0a0a0a]">
  <!-- Landing page (first visit / no auto-connect) -->
  {#if showLanding}
    <LandingPage
      onconnect={(autoConnect, tgids) => {
        if (autoConnect) {
          localStorage.setItem('norasector:auto-connect', '1');
        }
        initialSelection = tgids;
        showLanding = false;
        listen();
        setupCallbacks();
        connect();
      }}
    />
  {:else if !wasConnected}
    <div class="flex flex-1 items-center justify-center bg-[#0a0a0a]">
      {#if appState.connectionState === 'failed'}
        <button class="p-4" onclick={() => connect()}>Couldn’t connect. Try again</button>
      {:else}
        <span role="status">Connecting to NoraSector…</span>
      {/if}
    </div>
  {:else}
    <ScannerLayout {desktop} ontunechannel={tuneChannel} onopenrecordings={openHistory}>
      <Scanner bind:this={scanner} {desktop} ontunechannel={tuneChannel} onsetpriority={setPriority}
        onregion={() => showRegionPicker = true} onabout={() => showAbout = true}
        onsupport={() => showSupport = true} {failedHistory} onretry={refreshRecordings} />
    </ScannerLayout>
  {/if}

  <!-- Toast notifications -->
  {#if desktop && toastIncidents.length > 0}
    <div class="fixed top-14 left-3 z-[5000]">
      {#each toastIncidents as incident (incident.incident_id)}
        <Toast
          kind={incident.serious ? 'error' : 'warning'}
          title="New Incident"
          subtitle={incident.type}
          caption={incident.address}
          timeout={10000}
          ondismiss={() => dismissToast(incident.incident_id)}
        />
      {/each}
    </div>
  {/if}

  <!-- About modal -->
  <Modal bind:open={showAbout} title="About NoraSector">
    <div class="text-text-secondary text-sm space-y-3">
      <p>
        NoraSector is a web-based scanner for {region.name}. A software-defined radio
        receives transmissions and streams them to your browser over WebRTC.
      </p>
      <p>
        The project started in 2020 as a side project using custom SDR software called
        <a href="https://github.com/norasector/turbine" class="text-orange-400 hover:underline" target="_blank" rel="noopener">Turbine</a>,
        built for Motorola SmartNet. When King County migrated to P25, the project was shelved — adding
        P25 support seemed infeasible at the time.
      </p>
      <p>
        In early 2026 the project was revived. P25 support was added as a plugin to
        <a href="https://github.com/robotastic/trunk-recorder" class="text-orange-400 hover:underline" target="_blank" rel="noopener">trunk-recorder</a>,
        the web UI was rewritten in Svelte, and the infrastructure moved from Kubernetes on
        DigitalOcean to Fly.io.
        <a href="https://www.adamargo.com/blog/claude-the-necromancer/" class="text-orange-400 hover:underline" target="_blank" rel="noopener">Read more about NoraSector's return here</a>.
      </p>
      <p class="text-text-muted">
        Built by <a href="https://www.adamargo.com" class="text-orange-400 hover:underline" target="_blank" rel="noopener">Adam Argo</a>.
      </p>
      <button
        class="text-accent-orange hover:underline"
        onclick={() => { showAbout = false; showSupport = true; }}
      >
        Support NoraSector
      </button>
    </div>
  </Modal>

  <div class="relative z-[11001]">
    <Modal bind:open={showSupport} title="Support NoraSector" maxWidth="max-w-md">
      <div class="text-sm text-text-secondary space-y-4">
        <p>
          <strong class="text-text-primary">NoraSector is free to use, but not free to run.</strong>
        </p>
        <p>
          NoraSector operates dedicated radio receivers, ADS-B aircraft tracking, GPU-powered
          transcription and AI summaries, servers, and cloud infrastructure to make Seattle-area
          public-safety activity easier to understand.
        </p>
        <p>
          If you find it useful, contributions help cover the hardware, electricity, and hosting
          that keep it online.
        </p>
        <a
          href="https://ko-fi.com/norasector"
          target="_blank"
          rel="noopener noreferrer"
          class="action"
        >
          Support NoraSector on Ko-fi
        </a>
      </div>
    </Modal>
  </div>

  <!-- Region picker (from menu) -->
  <RegionPickerModal
    bind:open={showRegionPicker}
    onselect={(tgids) => {
      activityState.tunedTgids = tgids;
      sendTune(tgids);
      persistChannels(tgids);
    }}
  />

  <!-- Too many channels modal -->
  <Modal bind:open={showTooMany} title="Channel limit exceeded" primaryButtonText="OK" onprimary={() => (showTooMany = false)}>
    <p class="text-text-secondary">You may only tune up to {channelLimit} channels. Untune a channel and try again.</p>
  </Modal>

</div>
{/if}
