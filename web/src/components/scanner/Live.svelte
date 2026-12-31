<script lang="ts">
  import { untrack } from 'svelte';
  import { sineInOut } from 'svelte/easing';
  import { prefersReducedMotion } from 'svelte/motion';
  import { fly } from 'svelte/transition';
  import { colorForTimestamp } from '../../lib/utils/format';
  import { colorClasses } from '../shared/Tag.svelte';
  import { currentSpeaker, getActivityState, isSpeaking } from '../../lib/state/activity.svelte';
  import { getAliasName } from '../../lib/state/talkers.svelte';
  import BackButton from './BackButton.svelte';
  import { finishReplay, getAudioState, listen, replayTransmission, type Clip } from '../../lib/webrtc/audio.svelte';
  import type { Transmission } from '../../lib/webrtc/types';
  import { getConnectionState } from '../../lib/webrtc/connection.svelte';
  import { getAppState } from '../../lib/state/app.svelte';
  import { ageSecs, useNow } from '../../lib/utils/channels.svelte';
  import { age, broadcastLabel, channelName, duration, id, play, recent, transcript, type Channel } from './model';
  import PlayIcon from '../shared/icons/PlayIcon.svelte';
  import Speakers from './Speakers.svelte';
  import PinButton from './PinButton.svelte';
  import PatchLabel from './PatchLabel.svelte';
  import AirHeld from './AirHeld.svelte';
  import { liveGroup } from '../../lib/state/patches.svelte';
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
  const rewind = $derived(audio.rewind);
  const uploadSkewMs = 350;
  function matches(call: Transmission, r: Clip) {
    const delay = call.start_ms - Date.parse(r.timestamp);
    return delay >= -uploadSkewMs && delay <= 1800 && Math.abs(r.length_ms - call.duration_ms) < 450;
  }
  function started(item: Transmission | Clip) {
    return 'file_url' in item ? Date.parse(item.timestamp) : item.start_ms;
  }
  // Keep the playing call's identity through its upload. Newer calls and
  // saved files share one timeline, regardless of when their updates arrive.
  function row(c: Channel, callIds: Map<string, string>) {
    const selected = rewind && id(rewind) === id(c) ? rewind : undefined;
    const incoming = connected ? audio.transmissions.find(t => id(t) === id(c)) : undefined;
    const files = recent(c).slice(0, 5);
    const saved = selected && files.find(r => matches(selected, r));
    const uploaded = incoming && files.find(r => matches(incoming, r));

    // Reuse the replay button through upload and after the tuner drops the call.
    // Recheck known calls as their durations grow. Never key two buttons alike.
    for (const [url, key] of callIds) {
      if (key === incoming?.id || key === selected?.id || !files.some(r => r.file_url === url)) callIds.delete(url);
    }
    if (incoming && incoming.id !== selected?.id && uploaded) callIds.set(uploaded.file_url, incoming.id);
    if (selected && saved) callIds.set(saved.file_url, selected.id);

    const list: (Transmission | Clip)[] = files.filter(r => r !== saved);
    if (selected) list.push(selected);
    if (incoming && incoming.id !== selected?.id && !uploaded) {
      list.push(incoming);
    }
    if (selected || incoming) list.sort((a, b) => started(b) - started(a));
    return { saved, list: list.slice(0, 5) };
  }

  // Prefer the tuner's start for observed calls, even if the recorder's
  // timestamp is slightly later. History fills in calls missed while offline.
  function latestStart(c: Channel) {
    const live = audio.lastCallStarts[id(c)];
    const file = recent(c)[0];
    const saved = file ? Date.parse(file.timestamp) : 0;
    return live && saved <= live + uploadSkewMs ? live : saved;
  }
  const sortKey = 'norasector:channel-sort';
  const reducedMotion = $derived(prefersReducedMotion.current);
  let sort = $state(localStorage.getItem(sortKey) === 'name' ? 'name' : 'latest');
  const names = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
  const ordered = $derived(tuned.slice().sort((a, b) => {
    if (sort === 'name') return names.compare(channelName(a), channelName(b));
    return Number(id(b) === pin) - Number(id(a) === pin) || latestStart(b) - latestStart(a);
  }));

  // Keep the rising channel in front of the rows sliding down behind it.
  function moveChannel(_: Element, { from, to }: { from: DOMRect; to: DOMRect }) {
    const distance = from.top - to.top;
    if (!distance || prefersReducedMotion.current) return { duration: 0 };
    return {
      duration: 360,
      easing: sineInOut,
      css: (_: number, u: number) => `transform: translateY(${u * distance}px); z-index: ${distance > 0 ? 1 : 0}`,
    };
  }
  let deck: HTMLElement;
  let deckHeight = $state(0);
  let selectedGrow = $state<string>();
  function rewindCall(call: Transmission, button: HTMLButtonElement) {
    deckHeight = deck.getBoundingClientRect().height;
    // Keep its share of the row, so history loading after the tap still fits.
    selectedGrow = getComputedStyle(button).flexGrow;
    replayTransmission(call);
  }
  // History responses can replace an item while its media element keeps playing.
  const replay = $derived.by(() => {
    const clip = audio.clip;
    return clip && (recent(clip).find((r) => r.file_url === clip.file_url) ?? clip);
  });
  const replayBroadcast = $derived(replay && broadcastLabel(replay));
  // A priority transmission can originate outside the listener's dial.
  const broadcast = $derived(activity.activeChannel.priorityBroadcast ? activity.lastBroadcast : undefined);
  const confirmed = $derived(
    broadcast ?? (activity.isTransmitting
      ? tuned.find(
          (c) => c.tgid === activity.activeChannel.tgid && c.system_id === activity.activeChannel.system_id,
        )
      : undefined),
  );

  // The audio can arrive before the selected-channel message. Never pick
  // between simultaneous talkgroups based on whichever timestamp is newer.
  const connected = $derived(connection.dcConnected && app.connected);
  let signalPresent = $state(false);
  const transmitting = $derived.by(() => {
    if (!connected) return [];
    const now = Math.max(clock.now, Date.now());
    const calls = new Map<string, Channel>();
    for (const c of tuned) {
      if (!isSpeaking(c.system_id, c.tgid, now)) continue;
      const group = liveGroup(c);
      if (!calls.has(group) || id(c) === pin) calls.set(group, c);
    }
    return [...calls.values()];
  });
  const candidate = $derived(
    tuned.length === 1 ? tuned[0] : transmitting.length === 1 ? transmitting[0] : undefined,
  );

  // Leave the last name in place through short gaps, even if no waveform
  // was drawn. Only the much shorter audio lead window can label a new peak.
  const lastHeardMs = 3000;
  const audioLeadMs = 650;
  let tail = $state.raw<{ key: string; source?: number; fromTuner: boolean; pendingUntil: number }>();
  function updateSignal(present: boolean) {
    if (present && !signalPresent && tail) {
      // A short call can be announced and cleared before its audio arrives.
      tail = confirmed || tail.pendingUntil >= performance.now() ? { ...tail, pendingUntil: 0 } : undefined;
    }
    signalPresent = present;
  }
  $effect(() => {
    if (!connected || rewind) {
      tail = undefined;
    } else if (confirmed) {
      const pendingUntil = untrack(() => signalPresent) ? 0 : performance.now() + audioLeadMs;
      tail = { key: id(confirmed), source: activity.activeChannel.sourceId, fromTuner: true, pendingUntil };
    } else if (signalPresent) {
      // The audio can outlast the tuner's ID. A different busy channel
      // cannot take credit for that final syllable.
      const last = untrack(() => tail);
      if (!candidate || last?.fromTuner) return;
      const key = id(candidate);
      const source = currentSpeaker(candidate.system_id, candidate.tgid);
      if (source !== undefined || last?.key !== key) tail = { key, source, fromTuner: false, pendingUntil: 0 };
    } else if (tail) {
      const timer = setTimeout(() => (tail = undefined), lastHeardMs);
      return () => clearTimeout(timer);
    }
  });
  const previous = $derived(
    connected && !rewind && tail ? tuned.find((c) => id(c) === tail?.key) : undefined,
  );
  const active = $derived(confirmed ?? (signalPresent ? previous : undefined));
  const concurrent = $derived(broadcast ? [] : transmitting.filter((c) => !active || liveGroup(c) !== liveGroup(active)));
  const display = $derived(confirmed ?? previous);
  const displaySource = $derived(confirmed ? activity.activeChannel.sourceId : tail?.source);
  const lastHeard = $derived(!active && !signalPresent ? previous : undefined);
  export function liveSubtitle() {
    if (connected && display) return channelName(display) + (lastHeard ? ' · Last heard' : '');
  }
  const needsTap = $derived(connected && !replay && audio.status === 'blocked');

  // Live rewind shares the scanner's WebRTC stream, so the media element's
  // currentTime isn't the position in this call. Animate only the selected bar.
  function replayProgress(bar: HTMLSpanElement) {
    let shown: number | undefined;
    function paint(fraction: number) {
      shown = Math.max(0, Math.min(1, fraction));
      bar.style.transform = 'scaleX(' + shown + ')';
    }
    $effect(() => {
      const call = rewind;
      if (!call) return;
      const { live, position_ms: offset } = call;
      const duration = Math.max(1, call.duration_ms);
      const reported = offset / duration;
      if (audio.switching) return paint(0);
      if (!activity.visible || prefersReducedMotion.current) return paint(reported);
      if (shown === undefined) paint(reported);
      if (call.paused || audio.status !== 'playing') return;

      // The tuner reports every 500 ms. Advance both clocks while the call
      // is growing, ease out timing errors, and stop after two missed reports.
      const start = performance.now();
      const correction = (shown ?? reported) - reported;
      let frame: number;
      function draw(now: number) {
        const elapsed = Math.min(1000, Math.max(0, now - start));
        const total = duration + (live ? elapsed : 0);
        const position = (offset + elapsed) / total;
        const remaining = Math.max(0, 1 - elapsed / 250);
        paint(position + correction * remaining);
        if (elapsed < 1000 && (remaining > 0 || position < 1)) frame = requestAnimationFrame(draw);
      }
      frame = requestAnimationFrame(draw);
      return () => cancelAnimationFrame(frame);
    });
  }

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

<section bind:this={deck} class={['deck', { compact, citywide: !!replayBroadcast?.origin }]}
  style:min-height={!compact && rewind && deckHeight ? deckHeight + 'px' : undefined}>
  {#if compact}
    <strong class={['status', { priority: broadcast && !replay && audio.status === 'playing' }]}>
      <span></span>
      {#if !connected}Reconnecting…
      {:else if needsTap}Live
      {:else if replay || rewind}Replay · {channelName((replay ?? rewind)!)}
      {:else if audio.livePaused}Paused
      {:else if broadcast}Priority · {channelName(broadcast)}
      {:else if active}{channelName(active)}
      {:else if signalPresent}On air
      {:else if previous}Last heard · {channelName(previous)}
      {:else}Scanning{/if}
    </strong>
  {:else}
    <div class="between">
      {#if rewind}
        <strong class="status">
          {audio.status === 'paused' ? 'Replay paused' : audio.switching ? 'Rewinding…' : 'Replay'}
        </strong>
      {:else if replay}
        <BackButton onclick={finishReplay} />
      {:else}
        <strong class={['status', { priority: broadcast && audio.status === 'playing' }]}>
          <span></span>
          {#if !connected}Reconnecting…
          {:else if needsTap}Ready to listen
          {:else if audio.status === 'error'}Audio unavailable
          {:else if audio.status === 'starting'}Buffering…
          {:else if audio.status === 'paused'}Paused
          {:else if broadcast}Priority broadcast
          {:else if (active || signalPresent) && audio.status === 'playing'}On air
          {:else if lastHeard}Last heard
          {:else}Scanning{/if}
        </strong>
      {/if}
      {#if rewind}
        <small class="replay-time">{duration(rewind.position_ms / 1000)} / {duration(rewind.duration_ms / 1000)}</small>
      {:else if !replay && connected && display && displaySource}
        <Speakers system={display.system_id} channel={channelName(display)} live={displaySource}
          onfilter={(src) => onhistory(display, src)} />
      {:else if !replay}
        <button class="count" onclick={onchannels}>
          {tuned.length}
          {tuned.length === 1 ? 'channel' : 'channels'} ›
        </button>
      {/if}
    </div>
    {#if rewind}
      <div class="between current"><h1>{channelName(rewind)}</h1></div>
      <small class="live-context">
        {#if confirmed && liveGroup(confirmed) !== liveGroup(rewind)}
          Live now · {channelName(confirmed)}
        {:else if rewind.live}Still recording
        {:else}Replaying from the start{/if}
      </small>
    {:else if replay}
      <h1>{channelName(replay)}</h1>
      <small>Replay · {replayBroadcast && !replayBroadcast.origin ? replayBroadcast.title + ' · ' : ''}{age(clock.now, replay)} ago</small>
      {#if replayBroadcast?.origin}
        <small>
          <strong class="text-amber-400">{replayBroadcast.title}</strong><br />
          Originated on {replayBroadcast.origin}
        </small>
      {/if}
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
          {#if connected && !broadcast}<PinButton channel={display} />{/if}
        </div>
        <PatchLabel channel={display} />
      {:else if !tuned.length}
        <button onclick={onchannels}>Choose your channels ›</button>
      {:else if signalPresent && transmitting.length > 1}
        <div class="unidentified">
          Multiple channels active
        </div>
      {/if}
      {#if connected}
        {#each tuned as channel (id(channel))}
          <AirHeld {channel} now={clock.now} named={!display || id(display) !== id(channel)} />
        {/each}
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
      onsignal={updateSignal}
      receiver={connected && activity.visible && audio.userStartedListening && !needsTap
        ? connection.audioReceiver
        : null}
      channel={rewind ? 'replay:' + rewind.id : active ? id(active) : undefined}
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
    <label class="sort">
      <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor"
        stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
        <path d="M2 5l3-3 3 3M5 2v11m3-2 3 3 3-3M11 14V3" />
      </svg>
      {sort === 'name' ? 'Name' : 'Latest'}
      <select aria-label="Sort channels by" value={sort} onchange={(event) => {
        sort = event.currentTarget.value;
        localStorage.setItem(sortKey, sort);
      }}>
        <option value="latest">Latest transmission</option>
        <option value="name">Name</option>
      </select>
    </label>
    <button onclick={() => onhistory()}>All ›</button>
  </div>
  {#if failedHistory}<button onclick={onretry}>Couldn't load recordings. Retry</button>{/if}
  {#if activity.lastBroadcast}
    <button class="priority" onclick={() => onhistory(activity.lastBroadcast)}>
      Last priority broadcast · {channelName(activity.lastBroadcast)} ›
    </button>
  {/if}
  {#each ordered as c (id(c))}
    {const callIds = new Map<string, string>()}
    {const items = $derived(row(c, callIds))}
    {const rewinding = $derived(!!rewind && id(rewind) === id(c))}
    {const speaking = $derived(!rewind && connected && active && id(active) === id(c))}
    {const busy = $derived(!rewind && concurrent.includes(c))}
    {const radio = $derived(
      busy ? currentSpeaker(c.system_id, c.tgid) : speaking || (!active && previous === c) ? displaySource : undefined,
    )}
    <div class="swipe" animate:moveChannel>
      <div class={['channel', { speaking, busy, rewinding }]}>
        {#if speaking}<span class="sr-only">On air</span>{/if}
        <button class="title" onclick={() => onhistory(c)}>
          <span>{channelName(c)} ›</span>
          {#if rewinding}
            <small class="replay-label">{audio.status === 'paused' ? 'Paused' : 'Replay'}</small>
          {:else if radio}
            {#key radio}
              <small class="radio" data-radio={radio}>{getAliasName(c.system_id, radio) || '#' + radio}</small>
            {/key}
          {/if}
        </button>
        <PinButton channel={c} fullHeight />
        <AirHeld channel={c} now={clock.now} />
        <PatchLabel channel={c} />
        <div class="times">
          {#each items.list as item, i ('file_url' in item ? callIds.get(item.file_url) ?? item.file_url : item.id)}
            {const selected = $derived('file_url' in item ? audio.clip?.file_url === item.file_url : item.id === rewind?.id)}
            <button
              class={['border', { selected }, 'file_url' in item
                ? colorClasses[colorForTimestamp(ageSecs(clock.now, item.timestamp))]
                : { growing: true, saving: !item.live && !selected }]}
              style:flex-grow={'file_url' in item ? undefined
                : selected && selectedGrow ? selectedGrow : 1.55 + Math.min(1, item.duration_ms / 9000)}
              aria-label={'file_url' in item ? `${channelName(c)} recording ${age(clock.now, item)} ago`
                : `Replay ${channelName(c)} from the beginning, ${selected && items.saved ? 'saved' : item.live ? 'live' : 'saving'}`}
              aria-current={selected ? 'true' : undefined}
              onclick={(e) => {
                if ('file_url' in item) play(item);
                else if (selected && items.saved && !audio.transmissions.some(t => t.id === item.id)) play(items.saved);
                else rewindCall(item, e.currentTarget);
              }}
            >
              {#if 'file_url' in item}
                <span class="age" in:fly={{ y: 8, delay: reducedMotion ? 0 : 55, duration: reducedMotion ? 0 : 285 }}>
                  {selected && audio.status === 'playing' ? 'Ⅱ ' : i === 0 ? '▶ ' : ''}{age(clock.now, item)}{i === 0 ? ' ago' : ''}
                </span>
              {:else}
                <span class="timer" out:fly={{ y: -8, duration: reducedMotion ? 0 : 180, easing: sineInOut }}>
                  <svg aria-hidden="true" width="15" height="15" viewBox="0 0 20 20" fill="none"
                    stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                    <path d="M3 3v5h5M3 8a7 7 0 1 1 .8 6" />
                  </svg>
                  {duration((selected ? rewind!.position_ms : item.duration_ms) / 1000)}
                  {#if !selected && item.live}<span class="rec" aria-hidden="true"></span>{/if}
                </span>
                {#if selected}<span class="played" aria-hidden="true" {@attach replayProgress}></span>{/if}
              {/if}
            </button>
          {:else}
            <small>No recent recordings</small>
          {/each}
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
  .deck.citywide:not(.compact) {
    height: 14.5rem;
  }
  .deck:has(> :global(.patch)), .deck:has(> :global(.air-held)) {
    height: auto;
    min-height: 11.5rem;
  }
  .compact .status {
    display: block;
    max-width: 65%;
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
  .replay-time {
    font-variant-numeric: tabular-nums;
  }
  .live-context {
    text-overflow: ellipsis;
    white-space: nowrap;
    overflow: hidden;
    color: #bdbdbd;
  }
  .replay-label {
    margin-left: auto;
    font-size: 13px;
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
  .status.priority, button.priority {
    color: #fbbf24;
  }
  p {
    margin-top: 4px;
    line-height: 1.4;
    overflow-wrap: anywhere;
    min-height: 0;
    overflow-y: auto;
  }
  .sort {
    position: relative;
    display: flex;
    overflow: hidden;
    align-items: center;
    gap: 5px;
    margin-left: auto;
    padding-inline: 6px;
    min-height: 40px;
    font-size: 14px;
    font-weight: 600;
    color: var(--scanner-accent);
    border-radius: 8px;
  }
  .sort select {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    cursor: pointer;
  }
  .sort:has(:focus-visible) {
    outline: 2px solid currentColor;
  }
  .swipe {
    position: relative;
    background: #0a0a0a;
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
  .channel > :global(.patch) {
    grid-column: 1;
    margin: -3px 0 4px 16px;
  }
  .channel > :global(.air-held) {
    grid-column: 1;
    margin: -3px 0 5px 16px;
  }
  .channel:has(> :global(.patch)) > :global(.fullHeight),
  .channel:has(> :global(.air-held)) > :global(.fullHeight) {
    grid-row-end: 4;
  }
  .channel:has(> :global(.air-held)):has(> :global(.patch)) > :global(.fullHeight) {
    grid-row-end: 5;
  }
  @media (hover: hover) and (pointer: fine) {
    .swipe {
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
  .speaking,
  .rewinding {
    background: color-mix(in srgb, var(--color-accent-orange) 10%, transparent);
    border-radius: 10px;
  }
  .speaking, .rewinding {
    box-shadow: inset 3px 0 var(--scanner-accent);
  }
  .busy .title,
  .speaking .title, .rewinding .title {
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
  .speaking .title::before, .rewinding .title::before {
    background: var(--color-accent-orange);
    box-shadow: 0 0 9px color-mix(in srgb, var(--color-accent-orange) 65%, transparent);
  }
  .between button:last-child {
    white-space: nowrap;
  }
  .times {
    grid-column: 1;
    display: flex;
    align-items: center;
    min-height: 41px;
    gap: 6px;
    margin-top: 3px;
  }
  .times button {
    position: relative;
    overflow: hidden;
    flex: 1;
    border-radius: 10px;
    height: 41px;
    font-size: 13px;
  }
  .times button:first-child {
    flex: 1.85;
  }
  .age {
    display: block;
  }
  .timer {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    font-variant-numeric: tabular-nums;
  }
  .times .growing {
    min-width: 67px;
    flex-basis: 0;
    color: var(--scanner-accent);
    background: color-mix(in srgb, var(--scanner-accent) 15%, transparent);
    border: 1px solid color-mix(in srgb, currentColor 60%, transparent);
  }
  .growing.saving {
    color: #ffdabe;
    border-style: dashed;
  }
  .times .growing.selected {
    transition: none;
    background: var(--scanner-accent);
    color: #15100b;
    border-color: transparent;
    outline: none;
  }
  .times .growing.selected:focus-visible {
    outline: 2px solid var(--scanner-accent);
  }
  .played {
    position: absolute;
    inset: auto 0 0;
    height: 4px;
    background: currentColor;
    transform: scaleX(0);
    transform-origin: left;
  }
  .rec {
    width: 6px;
    height: 6px;
    background: currentColor;
    border-radius: 50%;
  }
  @media (prefers-reduced-motion: no-preference) {
    .times button {
      transition: flex-grow 360ms ease-in-out, background-color 360ms, border-color 360ms, color 360ms;
    }
    .times .growing { transition: flex-grow 480ms linear, border-color 240ms, color 240ms; }
    .rec { animation: breathe 1.2s ease-in-out infinite alternate; }
    @keyframes breathe { to { opacity: .4; } }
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
