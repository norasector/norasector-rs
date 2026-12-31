<script lang="ts">
  import { fetchRecordingsForChannel } from '../../lib/api/recordings';
  import { clipKey, mergeRecordings, preloadHistory } from '../../lib/state/recordings.svelte';
  import { getActivityState, type Broadcast } from '../../lib/state/activity.svelte';
  import { getAudioState, playClips, replayTransmission, type Clip } from '../../lib/webrtc/audio.svelte';
  import BackButton from './BackButton.svelte';
  import { getAliasName } from '../../lib/state/talkers.svelte';
  import Speakers from './Speakers.svelte';
  import DownloadIcon from '../shared/icons/DownloadIcon.svelte';
  import { useNow } from '../../lib/utils/channels.svelte';
  import { formatTime } from '../../lib/utils/format';
  import { broadcastLabel, channelName, channels, findBroadcast, id, recent, play, age, duration, transcript, type Channel } from './model';
  import type { Incident } from '../../lib/api/types';

  let {
    channel = null,
    incident,
    source,
    broadcast,
    onback,
  }: { onback?: () => void; channel: Channel | null; incident?: Incident; source?: number; broadcast?: Broadcast } = $props();
  let filter = $state<Channel | null>(null);
  let call = $state<Incident | undefined>();
  let target = $state.raw<Broadcast>();
  let fetched = $state.raw<Clip>();
  $effect(() => {
    filter = channel;
    call = incident;
    speaker = source;
    target = broadcast;
    fetched = undefined;
  });
  const audio = getAudioState();
  const activity = getActivityState();
  const clock = useNow();
  let minutes = $state(0);
  let retry = $state(0);
  let loading = $state(false);
  let failed = $state(false);
  const tuned = $derived(channels());
  const options = $derived(filter && !tuned.some((c) => id(c) === id(filter!)) ? [filter, ...tuned] : tuned);
  let speaker = $state<number>();
  let limit = $state(30);
  const featured = $derived(target && (findBroadcast(recent(target), target) ?? fetched));
  const live = $derived(audio.transmissions.find(c => c.id === target?.replayId));
  const waiting = $derived(target && clock.now - target.heardAt < 150_000);

  // The public channel window can outlast both the initial page and the
  // 500 clips kept in memory. Only page back as far as this broadcast.
  async function loadBroadcast(b: Broadcast, signal: AbortSignal) {
    const size = 250;
    for (let offset = 0; offset < 1000; offset += size) {
      const data = await fetchRecordingsForChannel(b.system_id, b.tgid, size, offset, signal);
      if (signal.aborted) return;
      if (!offset) mergeRecordings(data);
      const page = data[b.system_id]?.[b.tgid] ?? [];
      const match = findBroadcast(page, b);
      if (match) {
        fetched = { ...match, system_id: b.system_id, tgid: b.tgid };
        return;
      }
      if (page.length < size || Date.parse(page[page.length - 1].timestamp) < b.heardAt - 125_000) return;
    }
  }

  $effect(() => {
    retry;
    limit = 30;
    const c = filter;
    const controller = new AbortController();
    const { signal } = controller;
    loading = true;
    failed = false;
    const request = target ? loadBroadcast(target, signal)
      : c ? fetchRecordingsForChannel(c.system_id, c.tgid, 250, 0, signal).then(mergeRecordings)
        : preloadHistory(activity.tunedTgids);
    request
      .catch(() => {
        if (!signal.aborted) failed = true;
      })
      .finally(() => {
        if (!signal.aborted) loading = false;
      });
    return () => controller.abort();
  });

  // Relayed announcements may arrive on an untuned channel, so we cannot
  // rely on receiving recordings_updated. Stop on a match or navigation.
  $effect(() => {
    const b = target;
    if (!b || featured || loading || failed || !waiting || !activity.visible) return;
    const { system_id, tgid } = b;
    const controller = new AbortController();
    const { signal } = controller;
    let timer = setTimeout(check, 2500);
    async function check() {
      try {
        const data = await fetchRecordingsForChannel(system_id, tgid, 10, 0, signal);
        if (signal.aborted) return;
        mergeRecordings(data);
        timer = setTimeout(check, 5000);
      } catch {
        if (!signal.aborted) failed = true;
      }
    }
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  });

  const list = $derived.by(() => {
    const clips = filter ? recent(filter).slice() : tuned.flatMap(recent);
    if (featured && !clips.some(r => r.file_url === featured?.file_url)) clips.push(featured);
    return clips.sort((a, b) => Date.parse(b.timestamp) - Date.parse(a.timestamp));
  });
  const shown = $derived(
    list.filter(
      (r) =>
        (!minutes || Date.parse(r.timestamp) >= clock.now - minutes * 60000) &&
        (!speaker || r.source_ids?.includes(speaker) || r.speakers?.some((s) => s.src === speaker)),
    ),
  );
  // Promote the alert visually without changing the chronological playlist.
  const rows = $derived(featured ? shown.filter(r => r.file_url !== featured?.file_url) : shown);
  const speakerName = $derived.by(() => {
    if (!speaker || !filter) return;
    for (const r of list) {
      const tag = r.speakers?.find(s => s.src === speaker && s.tag)?.tag;
      if (tag) return tag;
    }
    return getAliasName(filter.system_id, speaker) || '#' + speaker;
  });
  const nearest = $derived.by(() => {
    if (!call) return;
    const time = Date.parse(call.datetime);
    return list
      .slice()
      .sort((a, b) => Math.abs(Date.parse(a.timestamp) - time) - Math.abs(Date.parse(b.timestamp) - time))[0];
  });
</script>

<div class="heading">
  {#if onback}<BackButton onclick={onback} />{/if}
  <h1>Recordings</h1>
</div>
<div class="filters">
  <select
    aria-label="Recording channel"
    value={filter ? id(filter) : ''}
    onchange={(e) => {
      filter = options.find((c) => id(c) === e.currentTarget.value) ?? null;
      call = undefined;
      speaker = undefined;
      target = undefined;
    }}
  >
    <option value="">My channels</option>
    {#each options as c}<option value={id(c)}>{channelName(c)}</option>{/each}
  </select>
  <select aria-label="Time window" bind:value={minutes} onchange={() => target = undefined}>
    <option value={0}>Recent</option>
    <option value={5}>Last 5 min</option>
    <option value={15}>Last 15 min</option>
    <option value={60}>Last hour</option>
    <option value={1440}>Last day</option>
  </select>
</div>
{#if call && nearest}
  <button class="incident" onclick={() => nearest && play(nearest)}>
    {call.type} · {call.address}<br />▶ Closest recording by time · {formatTime(nearest.timestamp)}
  </button>
{/if}
{#if target}
  <section class="broadcast" aria-label="Last priority broadcast" aria-live="polite">
    {#if featured}
      {@render recording(featured)}
    {:else}
      <div class="pending">
        <strong>Priority broadcast</strong>
        <small>{channelName(target)} · {formatTime(new Date(target.heardAt).toISOString())}</small>
        {#if live}
          <button class="chip" onclick={() => live && replayTransmission(live)}>▶ Replay from start</button>
        {:else if loading}
          <p>Looking for the recording…</p>
        {:else if failed}
          <button onclick={() => retry++}>Couldn’t load the broadcast. Retry</button>
        {:else if waiting}
          <p>Waiting for the recording. It will appear here automatically.</p>
        {:else}
          <p>This broadcast isn’t in recent recordings.</p>
          <button class="chip" onclick={() => retry++}>Check again</button>
        {/if}
      </div>
    {/if}
  </section>
{/if}
<div class="between">
  <small>{shown.length} recording{shown.length === 1 ? '' : 's'}{loading ? ' · Loading…' : ''}</small>
  {#if shown.length}
    <button class="chip" onclick={() => playClips(shown.slice().reverse())}>▶ Play oldest first</button>
  {/if}
</div>
{#if failed && (!target || featured)}<button onclick={() => retry++}>Couldn’t load history. Retry</button>{/if}
{#if speaker}
  <button class="chip" onclick={() => (speaker = undefined)}>Speaker {speakerName} ×</button>
{/if}
{#each rows.slice(0, limit) as r (clipKey(r))}
  {@render recording(r)}
{:else}
  {#if !target && !loading && !failed}<p>No recordings found in this window.</p>{/if}
{/each}

{#if rows.length > limit}<button class="chip" onclick={() => (limit += 30)}>Show more</button>{/if}

{#snippet recording(r: Clip)}
  {const selected = $derived(audio.clip?.file_url === r.file_url)}
  {const broadcast = $derived(broadcastLabel(r))}
  <div class="entry">
    <button class={['record', { selected }]} onclick={() => play(r)}>
      <span class="circle">{selected && audio.status === 'playing' ? 'Ⅱ' : '▶'}</span>
      <span class="body">
        <span class="between"><strong>{channelName(r)}</strong><small>{age(clock.now, r)} ago</small></span>
        {#if broadcast}
          <strong class="text-amber-400">{broadcast.title}</strong>
          {#if broadcast.origin}
            <small class="origin">Originated on {broadcast.origin}</small>
          {/if}
        {/if}
        <span class="text">{transcript(clock.now, r)}</span>
        <small>{duration(r.length_ms / 1000)} · {new Date(r.timestamp).toLocaleTimeString()}</small>
      </span>
    </button>
    <div class="extras">
      <Speakers
        system={r.system_id}
        recording={r}
        position={selected ? audio.position : undefined}
        onfilter={(src) => {
          target = undefined;
          filter = { system_id: r.system_id, tgid: r.tgid };
          speaker = src;
        }}
      />
      {#if selected}
        <a href={r.file_url} target="_blank" rel="noopener noreferrer" aria-label="Open recording file">
          <DownloadIcon />
        </a>
      {/if}
    </div>
  </div>
{/snippet}

<style>
  .heading {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .filters {
    display: flex;
    gap: 9px;
    margin: 12px 0;
  }
  select {
    min-width: 0;
    background: var(--color-surface-elevated);
    border-radius: 12px;
    padding: 10px;
    font-size: 14px;
    font-weight: 600;
  }
  select:first-child {
    flex: 1;
  }
  .record {
    width: 100%;
    display: flex;
    gap: 12px;
    align-items: center;
    text-align: left;
    padding: 13px 0;
  }
  .body {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .circle {
    display: grid;
    place-items: center;
    color: var(--scanner-accent);
    background: var(--color-surface-elevated);
    width: 39px;
    height: 39px;
    border-radius: 50%;
  }
  .selected .circle {
    color: #0a0a0a;
    background: var(--color-accent-orange);
  }
  .origin {
    display: block;
    font-weight: 600;
  }
  .text {
    display: block;
    font-size: 14px;
    color: #d4d4d4;
    margin: 3px 0;
  }
  .between small {
    white-space: nowrap;
  }
  .incident {
    padding: 12px;
    background: var(--color-surface-raised);
    border-radius: 14px;
    width: 100%;
    margin-bottom: 12px;
    text-align: left;
  }
  .extras {
    display: flex;
    gap: 8px;
    flex-wrap: nowrap;
    align-items: center;
    padding: 0 0 10px 48px;
  }
  .extras:empty {
    display: none;
  }
  .extras a {
    padding: 10px;
  }
  .entry {
    border-bottom: 1px solid var(--line);
  }
  .broadcast {
    border-left: 3px solid #fbbf24;
    padding: 0 12px;
    margin-bottom: 14px;
    background: #fbbf240d;
    border-radius: 0 12px 12px 0;
  }
  .broadcast .entry {
    border: 0;
  }
  .pending {
    display: grid;
    justify-items: start;
    padding: 12px 0;
    gap: 4px;
    font-size: 14px;
  }
  .pending strong {
    color: #fbbf24;
    font-size: 16px;
  }
  .pending button {
    min-height: 44px;
    color: var(--scanner-accent);
    margin-top: 4px;
  }
</style>
