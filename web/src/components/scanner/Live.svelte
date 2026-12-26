<script lang="ts">
  import { untrack } from 'svelte';
  import { colorForTimestamp } from '../../lib/utils/format';
  import { colorClasses } from '../shared/Tag.svelte';
  import { currentSpeaker, getActivityState, isSpeaking } from '../../lib/state/activity.svelte';
  import { getAliasName } from '../../lib/state/talkers.svelte';
  import BackButton from './BackButton.svelte';
  import { finishReplay, getAudioState, listen } from '../../lib/webrtc/audio.svelte';
  import { getConnectionState } from '../../lib/webrtc/connection.svelte';
  import { getAppState } from '../../lib/state/app.svelte';
  import { ageSecs, useNow } from '../../lib/utils/channels.svelte';
  import { age, channelName, id, play, recent, transcript, type Channel } from './model';
  import PlayIcon from '../shared/icons/PlayIcon.svelte';
  import Speakers from './Speakers.svelte';
  import PinButton from './PinButton.svelte';
  import RecordingWaveform from './RecordingWaveform.svelte';
  import LiveWaveform from './LiveWaveform.svelte';
  import ActiveChannelList from '../activity/ActiveChannelList.svelte';
  import type { TuneChannelHandler } from '../../lib/api/types';

  let {
    compact,
    tuned,
    onhistory,
    onchannels,
    ontunechannel,
    failedHistory,
    onretry,
  }: {
    compact: boolean;
    tuned: Channel[];
    onhistory: (c?: Channel, speaker?: number) => void;
    onchannels: () => void;
    ontunechannel: TuneChannelHandler;
    failedHistory: boolean;
    onretry: () => void;
  } = $props();

  const clock = useNow();
  const audio = getAudioState();
  const activity = getActivityState();
  const connection = getConnectionState();
  const app = getAppState();
  const pin = $derived(id(activity.priorityChannel));
  const ordered = $derived(
    tuned
      .slice()
      .sort(
        (a, b) =>
          Number(id(b) === pin) - Number(id(a) === pin) ||
          (Date.parse(recent(b)[0]?.timestamp) || 0) - (Date.parse(recent(a)[0]?.timestamp) || 0),
      ),
  );
  // History responses can replace an item while its media element keeps playing.
  const replay = $derived.by(() => {
    const clip = audio.clip;
    return clip && (recent(clip).find((r) => r.file_url === clip.file_url) ?? clip);
  });
  const confirmed = $derived(
    activity.isTransmitting
      ? tuned.find(
          (c) => c.tgid === activity.activeChannel.tgid && c.system_id === activity.activeChannel.system_id,
        )
      : undefined,
  );

  // The audio can arrive before the selected-channel message. Never pick
  // between simultaneous talkgroups based on whichever timestamp is newer.
  const connected = $derived(connection.dcConnected && app.connected);
  let signalPresent = $state(false);
  let traceVisible = $state(false);
  const transmitting = $derived.by(() => {
    if (!connected) return [];
    const now = Math.max(clock.now, Date.now());
    return tuned.filter((c) => isSpeaking(c.system_id, c.tgid, now));
  });
  const candidate = $derived(
    tuned.length === 1 ? tuned[0] : transmitting.length === 1 ? transmitting[0] : undefined,
  );
  const active = $derived(confirmed ?? (signalPresent && connected ? candidate : undefined));
  const concurrent = $derived(transmitting.filter((c) => c !== active));
  const source = $derived(
    confirmed ? activity.activeChannel.sourceId : active ? currentSpeaker(active.system_id, active.tgid) : undefined,
  );

  // Keep live identity independent of the replay view. A short transmission
  // can be announced and cleared before the phone renders its first peak.
  let tail = $state.raw<{ key: string; source?: number; pendingUntil: number }>();
  function updateSignal(present: boolean) {
    if (present && !signalPresent && tail) {
      // Only carry an ID into a new burst if it arrived just ahead of the
      // audio. A trace from a previous burst can remain visible for seconds.
      tail = tail.pendingUntil >= performance.now() ? { ...tail, pendingUntil: 0 } : undefined;
    }
    signalPresent = present;
  }
  $effect(() => {
    if (!connected) {
      tail = undefined;
    } else if (active) {
      const pendingUntil = untrack(() => signalPresent) ? 0 : performance.now() + 650;
      tail = { key: id(active), source, pendingUntil };
    } else if (!traceVisible && !signalPresent) {
      const timer = setTimeout(() => (tail = undefined), 650);
      return () => clearTimeout(timer);
    }
  });
  const previous = $derived(
    (traceVisible || signalPresent) && connected ? tuned.find((c) => id(c) === tail?.key) : undefined,
  );
  const display = $derived(active ?? previous);
  const displaySource = $derived(active ? source : tail?.source);
  const needsTap = $derived(connected && !replay && audio.status === 'blocked');

  function showPrompt(dialog: HTMLDialogElement) {
    const signal = dialog.parentElement!;
    function align() {
      const rect = signal.getBoundingClientRect();
      dialog.style.setProperty('--x', rect.left + rect.width / 2 + 'px');
      dialog.style.setProperty('--y', rect.top + rect.height / 2 + 'px');
    }
    dialog.showModal();
    align();
    const observer = new ResizeObserver(align);
    observer.observe(signal);
    window.addEventListener('resize', align);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', align);
      dialog.close();
    };
  }
</script>

<section class={['deck', { compact }]}>
  {#if compact}
    <strong class="status">
      <span></span>
      {#if !connected}Reconnecting…
      {:else if needsTap}Live
      {:else if replay}Replay · {channelName(replay)}
      {:else if audio.livePaused}Paused
      {:else if active}{channelName(active)}
      {:else if signalPresent}On air
      {:else if previous}Last heard · {channelName(previous)}
      {:else}Scanning{/if}
    </strong>
  {:else}
    <div class="between">
      {#if replay}
        <BackButton onclick={finishReplay} />
      {:else}
        <strong class="status">
          <span></span>
          {#if !connected}Reconnecting…
          {:else if needsTap}Ready to listen
          {:else if audio.status === 'error'}Audio unavailable
          {:else if audio.status === 'starting'}Buffering…
          {:else if audio.status === 'paused'}Paused
          {:else if (active || signalPresent) && audio.status === 'playing'}On air
          {:else if !active && !signalPresent && previous}Last heard
          {:else}Scanning{/if}
        </strong>
      {/if}
      {#if !replay && connected && display && displaySource}
        <Speakers system={display.system_id} channel={channelName(display)} live={displaySource}
          onfilter={(src) => onhistory(display, src)} />
      {:else if !replay}
        <button class="count" onclick={onchannels}>
          {tuned.length}
          {tuned.length === 1 ? 'channel' : 'channels'} ›
        </button>
      {/if}
    </div>
    {#if replay}
      <h1>{channelName(replay)}</h1>
      <small>Replay · {age(clock.now, replay)} ago</small>
      <Speakers
        system={replay.system_id}
        recording={replay}
        position={audio.position}
        onfilter={(src) => onhistory(replay, src)}
      />
      <p>{transcript(clock.now, replay)}</p>
    {:else}
      {#if display}
        <div class="between current">
          <h1>{channelName(display)}</h1>
          {#if connected}<PinButton channel={display} />{/if}
        </div>
      {:else if !tuned.length}
        <button onclick={onchannels}>Choose your channels ›</button>
      {:else if signalPresent && transmitting.length > 1}
        <div class="unidentified">
          Multiple channels active
        </div>
      {/if}
      {#if concurrent.length}
        <div class="concurrent">
          {active ? 'Also active' : 'Active'} · {concurrent.map(channelName).join(' · ')}
        </div>
      {/if}
    {/if}
  {/if}
  <div class={['signal', { recording: !!replay, mini: !compact && !!replay }]}>
    <LiveWaveform
      hidden={!!replay}
      ontrace={(visible) => (traceVisible = visible)}
      onsignal={updateSignal}
      receiver={connected && activity.visible && audio.userStartedListening && !needsTap
        ? connection.audioReceiver
        : null}
      channel={active ? id(active) : undefined}
    />
    {#if replay}
      <RecordingWaveform />
    {/if}
    {#if needsTap}
      <dialog {@attach showPrompt} aria-label="Start live audio" oncancel={() => listen(false)}>
        <button class="start-live" onclick={() => listen()}>
          <span><PlayIcon class="size-8" />Tap to listen</span>
        </button>
      </dialog>
    {/if}
  </div>
</section>
{#if !compact}
  <div class="between">
    <h2>Recent recordings</h2>
    <button onclick={() => onhistory()}>All ›</button>
  </div>
  {#if failedHistory}<button onclick={onretry}>Couldn't load recordings. Retry</button>{/if}
  {#each ordered as c (id(c))}
    {const list = $derived(recent(c).slice(0, 5))}
    {const speaking = $derived(connected && active && id(active) === id(c))}
    {const busy = $derived(concurrent.includes(c))}
    {const radio = $derived(speaking ? source : busy ? currentSpeaker(c.system_id, c.tgid) : undefined)}
    <div class="swipe">
      <div class={['channel', { speaking, busy }]}>
        {#if speaking}<span class="sr-only">On air</span>{/if}
        <button class="title" onclick={() => onhistory(c)}>
          <span>{channelName(c)} ›</span>
          {#if radio}
            {#key radio}
              <small class="radio" data-radio={radio}>{getAliasName(c.system_id, radio) || '#' + radio}</small>
            {/key}
          {/if}
        </button>
        <PinButton channel={c} fullHeight />
        <div class="times">
          {#each list as r, i (r.file_url)}
            {const selected = $derived(audio.clip?.file_url === r.file_url)}
            <button
              class={['border', colorClasses[colorForTimestamp(ageSecs(clock.now, r.timestamp))], { selected }]}
              aria-label="{channelName(c)} recording {age(clock.now, r)} ago"
              onclick={() => play(r)}
            >
              {selected && audio.status === 'playing' ? 'Ⅱ ' : i === 0 ? '▶ ' : ''}{age(clock.now, r)}{i === 0
                ? ' ago'
                : ''}
            </button>
          {:else}<small>No recent recordings</small>{/each}
        </div>
      </div>
      <button
        class="remove"
        aria-label="Remove {channelName(c)} from my channels"
        onclick={() => ontunechannel({ system_id: c.system_id, tgid: c.tgid, addOnly: false })}
      >
        Remove
      </button>
    </div>
  {/each}
  <ActiveChannelList {ontunechannel} />
{/if}

<style>
  button:where(:not(.times button)) {
    color: var(--scanner-accent);
  }
  button {
    min-height: 36px;
    font-size: 14px;
    font-weight: 600;
  }
  .signal {
    height: 48px;
    margin-top: auto;
    contain: strict;
    overflow: hidden;
  }
  dialog {
    position: fixed;
    inset: 0;
    margin: 0;
    padding: 0;
    border: 0;
    width: 100%;
    height: 100%;
    max-width: none;
    max-height: none;
    background: transparent;
    touch-action: manipulation;
  }
  dialog::backdrop {
    background: rgb(0 0 0 / 58%);
  }
  .start-live {
    display: block;
    width: 100%;
    height: 100%;
    cursor: pointer;
  }
  .start-live span {
    position: absolute;
    left: clamp(108px, var(--x), 100% - 108px);
    top: clamp(40px, var(--y), 100% - 40px);
    translate: -50% -50%;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 0 26px 0 16px;
    height: 56px;
    border-radius: 28px;
    color: #0a0a0a;
    background: var(--color-accent-orange);
    box-shadow: 0 5px 24px #0009;
    font-size: 18px;
    font-weight: 750;
    white-space: nowrap;
  }
  .start-live:focus-visible span {
    outline: 2px solid white;
    outline-offset: 4px;
  }
  @media (prefers-reduced-motion: no-preference) {
    .start-live span {
      animation: bounce 1.4s ease-in-out infinite;
    }
  }
  @keyframes bounce {
    0%, 100% { transform: translateY(5px); }
    50% { transform: translateY(-5px); }
  }
  .recording :global(.waveform) {
    opacity: 0;
  }
  .signal.mini {
    position: absolute;
    right: 16px;
    top: 10px;
    height: 44px;
    width: 55%;
  }
  .deck {
    position: relative;
    height: 11.5rem;
    display: flex;
    flex-direction: column;
    overflow-y: auto;
    background: var(--color-surface-raised);
    padding: 10px 16px 16px;
    border-radius: 19px;
    margin-bottom: 13px;
  }
  .deck.compact {
    height: 54px;
    flex-direction: row;
    gap: 12px;
    align-items: center;
    padding: 6px 13px;
    border-radius: 14px;
  }
  .compact .status {
    display: block;
    max-width: 48%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .compact .status span {
    display: inline-block;
    margin-right: 7px;
  }
  .compact .signal {
    flex: 1;
    height: 40px;
    margin: 0;
  }
  .deck > :global(:not(p)) {
    flex-shrink: 0;
  }
  .deck > button {
    align-self: flex-start;
  }
  .deck h1 {
    margin: 0 0 2px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .unidentified {
    color: #a3a3a3;
    line-height: 44px;
  }
  .current {
    margin-right: -10px;
  }
  .status {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 7px;
    color: var(--scanner-accent);
    font-size: 13px;
  }
  .status span {
    background: currentColor;
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }
  p {
    margin-top: 4px;
    line-height: 1.4;
    overflow-wrap: anywhere;
    min-height: 0;
    overflow-y: auto;
  }
  .swipe {
    display: flex;
    margin-inline: -10px;
    overflow-x: auto;
    overscroll-behavior-x: contain;
    scroll-snap-type: x mandatory;
    scrollbar-width: none;
    border-bottom: 1px solid var(--line);
  }
  .swipe::-webkit-scrollbar {
    display: none;
  }
  .remove {
    flex: 0 0 88px;
    scroll-snap-align: end;
    background: #ad262d;
    color: white;
    border-radius: 10px;
    margin-block: 6px;
  }
  .channel {
    flex: 0 0 100%;
    min-width: 0;
    scroll-snap-align: start;
    display: grid;
    grid-template-columns: minmax(0, 1fr) 44px;
    column-gap: 8px;
    padding-block: 6px 12px;
  }
  @media (hover: hover) and (pointer: fine) {
    .swipe {
      position: relative;
      overflow: visible;
      scroll-snap-type: none;
    }
    .swipe .remove {
      position: absolute;
      top: 6px;
      right: 52px;
      margin: 0;
      width: 64px;
      background: none;
      color: #b0b0b0;
      font-size: 12px;
    }
    .swipe .remove:is(:hover, :focus-visible) {
      background: #ad262d30;
      color: #ff9696;
    }
    .swipe .title {
      margin-right: 68px;
      overflow-wrap: anywhere;
    }
  }
  .title {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    color: white;
    text-align: left;
    font-size: 16px;
    font-weight: 650;
  }
  .title span, .radio {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .radio {
    flex: none;
    max-width: 46%;
    margin-left: auto;
    color: #dedede;
    font-size: 13px;
    font-weight: 500;
    font-variant-numeric: tabular-nums;
  }
  @media (prefers-reduced-motion: no-preference) {
    .radio { animation: identify 500ms ease-out; }
    @keyframes identify { from { color: var(--scanner-accent); } }
  }
  .deck .between {
    min-height: 44px;
  }
  .count {
    margin-left: auto;
  }
  .channel {
    padding-inline: 10px 0;
    transition:
      background-color 120ms,
      box-shadow 120ms;
  }
  .concurrent {
    color: var(--scanner-accent);
    font-size: 13px;
    line-height: 20px;
    font-weight: 600;
    white-space: nowrap;
    overflow-x: auto;
    scrollbar-width: none;
  }
  .busy,
  .speaking {
    background: color-mix(in srgb, var(--color-accent-orange) 10%, transparent);
    border-radius: 10px;
  }
  .speaking {
    box-shadow: inset 3px 0 var(--scanner-accent);
  }
  .busy .title,
  .speaking .title {
    color: var(--scanner-accent);
  }
  .title::before {
    content: '';
    display: inline-block;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: #525252;
    flex: none;
  }
  .busy .title::before,
  .speaking .title::before {
    background: var(--color-accent-orange);
    box-shadow: 0 0 9px color-mix(in srgb, var(--color-accent-orange) 65%, transparent);
  }
  .between button:last-child {
    white-space: nowrap;
  }
  .times {
    grid-column: 1;
    display: flex;
    gap: 6px;
    margin-top: 3px;
  }
  .times button {
    flex: 1;
    border-radius: 10px;
    height: 41px;
    font-size: 13px;
  }
  .times button:first-child {
    flex: 1.85;
  }
  .times button.selected {
    outline: 2px solid var(--scanner-accent);
    outline-offset: 1px;
  }
  @media (max-width: 360px) {
    .times {
      gap: 4px;
    }
    .times button {
      font-size: 12px;
    }
  }
</style>
