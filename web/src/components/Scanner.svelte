<script lang="ts">
  import type { Incident, TuneChannelHandler, SetPriorityHandler } from '../lib/api/types';
  import { onMount, tick } from 'svelte';
  import { finishReplay, getAudioState, setSpeechClarity } from '../lib/webrtc/audio.svelte';
  import { fetchAliases } from '../lib/api/talkers';
  import { getTalkerState } from '../lib/state/talkers.svelte';
  import { getActivityState } from '../lib/state/activity.svelte';
  import { getShareUrl } from '../lib/state/channels.svelte';
  import { channelPresets, generateChannelLink } from '../lib/utils/channels';
  import { channels, channelName, id, type Channel } from './scanner/model';
  import Player from './scanner/Player.svelte';
  import Live from './scanner/Live.svelte';
  import History from './scanner/History.svelte';
  import ChannelBrowser from './activity/ChannelBrowser.svelte';
  import { support } from '../lib/site';
  import Modal from './shared/Modal.svelte';
  import BrandMark from './shared/BrandMark.svelte';
  import SiteFeature from './shared/SiteFeature.svelte';
  import ChevronIcon from './shared/icons/ChevronIcon.svelte';
  import Antenna from './shared/icons/AntennaIcon.svelte';
  import Clock from './shared/icons/ClockIcon.svelte';
  import Headphones from './shared/icons/HeadphonesIcon.svelte';
  import MapPin from './shared/icons/MapIcon.svelte';
  import Summary from './shared/icons/TranscriptIcon.svelte';

  let {
    desktop,
    ontunechannel,
    onsetpriority,
    onregion,
    onabout,
    onsupport,
    failedHistory,
    onretry,
  }: {
    desktop: boolean;
    ontunechannel: TuneChannelHandler;
    onsetpriority: SetPriorityHandler;
    onregion: () => void;
    onabout: () => void;
    onsupport: () => void;
    failedHistory: boolean;
    onretry: () => void;
  } = $props();
  const activity = getActivityState();
  const audio = getAudioState();
  onMount(() => {
    const talkers = getTalkerState();
    if (!talkers.aliases.length)
      fetchAliases()
        .then((aliases) => (talkers.aliases = aliases ?? []))
        .catch(() => {}); // Numeric source IDs remain available offline.
  });
  const tuned = $derived(channels());
  const region = $derived(
    channelPresets.find((p) => generateChannelLink(p.tgids) === generateChannelLink(activity.tunedTgids))
      ?.label ?? 'My channels',
  );
  const tabs = $derived([
    { name: 'Live', icon: Antenna },
    { name: 'Recordings', icon: Clock },
    { name: 'Channels', icon: Headphones },
    ...(desktop ? [] : [{ name: 'Fire map', icon: MapPin }]),
    { name: 'Blotter', icon: Summary },
  ]);
  let tab = $state('Live');
  let filter = $state<Channel | null>(null);
  let call = $state<Incident>();
  let source = $state<number>();
  let menu = $state(false);
  let sharing = $state(false);
  let autoConnect = $state(!!localStorage.getItem('norasector:auto-connect'));
  let content: HTMLDivElement;
  let liveScroll = $state<number>();
  // Keep Recordings in the same document so the browser's back gesture
  // can restore Live without replacing the WebRTC connection.
  function historyFromLive(channel?: Channel, speaker?: number, detail = true) {
    const top = detail ? content.scrollTop : undefined;
    const entry = {
      channel: channel && { system_id: channel.system_id, tgid: channel.tgid },
      speaker,
      top,
    };
    history.pushState({ noraRecordings: entry }, '');
    openHistory(channel, undefined, speaker);
    liveScroll = top;
  }

  function navigateHistory(event: PopStateEvent) {
    const entry = event.state?.noraRecordings;
    if (entry) {
      openHistory(entry.channel, undefined, entry.speaker);
      liveScroll = entry.top;
    } else if (tab === 'Recordings') {
      void backToLive();
    }
  }

  async function backToLive() {
    const top = liveScroll ?? 0;
    go('Live');
    await tick();
    if (tab === 'Live') content.scrollTop = top;
  }
  function go(name: string) {
    if (name === 'Live' && audio.clip) finishReplay();
    // Consume the entry on explicit navigation too. The popstate handler
    // ignores it once another tab is already selected.
    if (tab === 'Recordings' && name !== tab && history.state?.noraRecordings) history.back();
    menu = false;
    tab = name;
    if (content) content.scrollTop = 0;
  }
  export function openHistory(channel?: Channel, incident?: Incident, speaker?: number) {
    liveScroll = undefined;
    source = speaker;
    filter = channel ?? null;
    call = incident;
    go('Recordings');
  }
  $effect(() => {
    if (desktop && tab === 'Fire map') go('Live');
  });
  const subtitle = $derived(
    activity.isTransmitting && activity.activeChannel.tgid
      ? channelName(activity.activeChannel as Channel)
      : tuned.length
        ? 'Scanning · ' + region
        : 'No channels selected',
  );
</script>

<svelte:window onpopstate={navigateHistory} />

<div class="scanner">
  <header class="between">
    <button class="brand" aria-label="NoraSector menu" onclick={() => (menu = true)}>
      <BrandMark />
      NoraSector
    </button>
    {#if support}
      <a class="donate" href={support.url} target="_blank" rel="noopener noreferrer">
        ♥ Donate
      </a>
    {/if}
    <button class="chip region" onclick={onregion} aria-label="Change region, {region}">
      <span>{region}</span><ChevronIcon direction="down" class="size-4 shrink-0" />
    </button>
  </header>
  <div bind:this={content} class={['content', { flush: tab === 'Fire map' }]}>
    {#if tab === 'Live' || tab === 'Recordings'}
      <Live
        compact={tab === 'Recordings'}
        {tuned}
        {ontunechannel}
        {failedHistory}
        {onretry}
        onhistory={historyFromLive}
        onchannels={() => go('Channels')}
      />
    {/if}
    {#if tab === 'Recordings'}
      <History
        channel={filter}
        incident={call}
        {source}
        onback={liveScroll === undefined ? undefined : backToLive}
      />
    {:else if tab === 'Channels'}
      <div class="between">
        <h1>Channels</h1>
        <button class="chip" onclick={onregion}>Starter packs</button>
      </div>
      <label class="priority">
        Priority
        <select
          value={activity.priorityChannel?.tgid ? id(activity.priorityChannel) : ''}
          onchange={(e) =>
            onsetpriority(tuned.find((c) => id(c) === e.currentTarget.value) ?? { system_id: 0, tgid: 0 })}
        >
          <option value="">None</option>
          {#each tuned as c}<option value={id(c)}>{channelName(c)}</option>{/each}
        </select>
      </label>
      <p class="hint">A pinned channel interrupts other live calls. Tap a channel to add or remove it.</p>
      <ChannelBrowser {ontunechannel} onopenrecordings={openHistory} />
    {:else if tab === 'Fire map' && !desktop}
      {#await import('./map/MapContainer.svelte')}
        <p>Loading map…</p>
      {:then map}
        <map.default
          {ontunechannel}
          onplayrecordings={({ channel, incident }) => openHistory(channel, incident)}
        />
      {:catch}
        <p>Couldn't load the map. Reopen the tab to retry.</p>
      {/await}
    {:else if tab === 'Blotter'}
      {#await import('./activity/SummaryPanel.svelte') then summary}
        <summary.default />
      {/await}
    {/if}
  </div>
  <Player count={tuned.length} {subtitle} onchannels={() => go('Channels')} />
  <nav>
    {#each tabs as item}
      <button
        class={{ active: tab === item.name }}
        aria-current={tab === item.name ? 'page' : undefined}
        onclick={() => {
          if (item.name !== 'Recordings') go(item.name);
          else if (tab === 'Live') historyFromLive(undefined, undefined, false);
          else openHistory();
        }}
      >
        <item.icon class="size-5" />{item.name}
      </button>
    {/each}
  </nav>
</div>
<Modal bind:open={menu} title="NoraSector">
  <div class="menu">
    <small>{activity.totalListeners} listening</small>
    <SiteFeature placement="menu" />
    <label class="flex items-center gap-3 py-3">
      <input
        type="checkbox"
        class="size-5 accent-accent-orange"
        checked={autoConnect}
        onchange={(event) => {
          autoConnect = event.currentTarget.checked;
          if (autoConnect) localStorage.setItem('norasector:auto-connect', '1');
          else localStorage.removeItem('norasector:auto-connect');
        }}
      />
      Connect automatically when I return
    </label>
    <label class="flex items-center gap-3 py-3">
      <input
        type="checkbox"
        class="size-5 shrink-0 accent-accent-orange"
        aria-label="Speech clarity"
        aria-describedby="clarity-info"
        checked={audio.speechClarity}
        onchange={(event) => setSpeechClarity(event.currentTarget.checked)}
      />
      <span>Speech clarity<small id="clarity-info" class="block text-neutral-400">Emphasize voices on live radio and replay.</small></span>
    </label>
    <button onclick={() => go('Blotter')}>Blotter · Radio summaries</button>
    <button
      onclick={() => {
        sharing = true;
      }}
    >
      Share tuned channels
    </button>
    {#if sharing}<input
        readonly
        value={getShareUrl(activity.tunedTgids)}
        aria-label="Channel link"
        onclick={(e) => e.currentTarget.select()}
      />{/if}
    <button
      onclick={() => {
        menu = false;
        onabout();
      }}
    >
      About
    </button>
    {#if support}
      <button
        onclick={() => {
          menu = false;
          onsupport();
        }}
      >
        {support.title}
      </button>
    {/if}
  </div>
</Modal>

<style>
  .scanner {
    --line: var(--color-border);
    --color-text-muted: #a3a3a3;
    display: flex;
    flex-direction: column;
    height: 100%;
    min-width: 0;
    background: #0a0a0a;
    color: #fafafa;
    font:
      15px/1.4 -apple-system,
      BlinkMacSystemFont,
      system-ui,
      sans-serif;
  }
  .scanner :global(.between) {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  header {
    padding: 10px 16px;
    border-bottom: 1px solid var(--line);
  }
  .donate {
    margin-left: auto;
    white-space: nowrap;
    font-size: 13px;
    font-weight: 650;
    color: #ffbf89;
    padding: 11px 3px;
  }
  .region {
    display: flex;
    gap: 5px;
    align-items: center;
    min-width: 0;
  }
  .region span {
    white-space: nowrap;
    text-overflow: ellipsis;
    overflow: hidden;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 6px;
    font-weight: 750;
    font-size: 18px;
    letter-spacing: -0.7px;
  }
  .content {
    flex: 1;
    min-height: 0;
    overflow: auto;
    overscroll-behavior: contain;
    padding: 16px 17px;
    isolation: isolate;
  }
  .flush {
    padding: 0;
    overflow: hidden;
  }
  .scanner :global(.chip) {
    background: var(--color-surface-elevated);
    border-radius: 24px;
    padding: 10px 14px;
    font-size: 13px;
    font-weight: 600;
    color: var(--scanner-accent);
  }
  header :global(.chip) {
    color: white;
  }
  .scanner :global(button),
  .menu button {
    cursor: pointer;
    touch-action: manipulation;
  }
  .scanner :global(button:active) {
    opacity: 0.72;
  }
  .scanner :global(h1) {
    font-size: 27px;
    line-height: 1.2;
    letter-spacing: -1px;
    font-weight: 750;
  }
  .scanner :global(h2) {
    font-size: 19px;
    letter-spacing: -0.5px;
    font-weight: 700;
  }
  .scanner :global(small) {
    font-size: 13px;
    line-height: 1.4;
    color: #b0b0b0;
  }
  nav {
    display: flex;
    padding: 6px 3px max(8px, env(safe-area-inset-bottom));
    border-top: 1px solid var(--line);
  }
  nav button {
    display: flex;
    align-items: center;
    flex-direction: column;
    min-width: max-content;
    min-height: 44px;
    gap: 4px;
    padding: 4px 3px;
    flex: 1;
    color: #b0b0b0;
    font-size: 12px;
    font-weight: 550;
  }
  nav button.active {
    color: var(--scanner-accent);
  }
  .menu input[readonly] {
    min-width: 0;
    background: var(--color-surface-elevated);
    padding: 10px;
    border-radius: 12px;
  }
  .menu {
    display: grid;
    gap: 4px;
  }
  .menu button {
    text-align: left;
    padding: 13px 0;
    border-bottom: 1px solid var(--color-border);
  }
  .hint {
    color: #b0b0b0;
    font-size: 13px;
    margin-bottom: 8px;
  }
  .priority {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 12px 0;
  }
  select {
    background: var(--color-surface-elevated);
    border-radius: 10px;
    padding: 10px;
    flex: 1;
    min-width: 0;
  }
  @media (max-width: 360px) {
    nav button {
      font-size: 11px;
    }
    .content:not(.flush) {
      padding: 12px;
    }
    header {
      padding: 8px 10px;
    }
    .brand {
      font-size: 15px;
    }
    .scanner :global(.chip) {
      padding: 9px;
      font-size: 12px;
    }
  }
</style>
