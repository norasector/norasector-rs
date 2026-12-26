<script lang="ts">
  import { fetchRecordingsForChannel } from '../../lib/api/recordings';
  import { clipKey, mergeRecordings, preloadHistory } from '../../lib/state/recordings.svelte';
  import { getActivityState } from '../../lib/state/activity.svelte';
  import { getAudioState, playClips } from '../../lib/webrtc/audio.svelte';
  import BackButton from './BackButton.svelte';
  import { getAliasName } from '../../lib/state/talkers.svelte';
  import Speakers from './Speakers.svelte';
  import DownloadIcon from '../shared/icons/DownloadIcon.svelte';
  import { useNow } from '../../lib/utils/channels.svelte';
  import { formatTime } from '../../lib/utils/format';
  import { channelName, channels, id, recent, play, age, duration, transcript, type Channel } from './model';
  import type { Incident } from '../../lib/api/types';

  let {
    channel = null,
    incident,
    source,
    onback,
  }: { onback?: () => void; channel: Channel | null; incident?: Incident; source?: number } = $props();
  let filter = $state<Channel | null>(null);
  let call = $state<Incident | undefined>();
  $effect(() => {
    filter = channel;
    call = incident;
    speaker = source;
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
  $effect(() => {
    retry;
    limit = 30;
    const c = filter;
    let disposed = false;
    loading = true;
    failed = false;
    const request = c
      ? fetchRecordingsForChannel(c.system_id, c.tgid).then(mergeRecordings)
      : preloadHistory(activity.tunedTgids);
    request
      .catch(() => {
        if (!disposed) failed = true;
      })
      .finally(() => {
        if (!disposed) loading = false;
      });
    return () => {
      disposed = true;
    };
  });

  const list = $derived(
    (filter ? recent(filter) : tuned.flatMap(recent))
      .slice()
      .sort((a, b) => Date.parse(b.timestamp) - Date.parse(a.timestamp)),
  );
  const shown = $derived(
    list.filter(
      (r) =>
        (!minutes || Date.parse(r.timestamp) >= clock.now - minutes * 60000) &&
        (!speaker || r.source_ids?.includes(speaker) || r.speakers?.some((s) => s.src === speaker)),
    ),
  );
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
    }}
  >
    <option value="">My channels</option>
    {#each options as c}<option value={id(c)}>{channelName(c)}</option>{/each}
  </select>
  <select aria-label="Time window" bind:value={minutes}>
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
<div class="between">
  <small>{shown.length} recording{shown.length === 1 ? '' : 's'}{loading ? ' · Loading…' : ''}</small>
  {#if shown.length}
    <button class="chip" onclick={() => playClips(shown.slice().reverse())}>▶ Play oldest first</button>
  {/if}
</div>
{#if failed}<button onclick={() => retry++}>Couldn’t load history. Retry</button>{/if}
{#if speaker}
  <button class="chip" onclick={() => (speaker = undefined)}>Speaker {speakerName} ×</button>
{/if}
{#each shown.slice(0, limit) as r (clipKey(r))}
  {const selected = $derived(audio.clip?.file_url === r.file_url)}
  <div class="entry">
    <button class={['record', { selected }]} onclick={() => play(r)}>
      <span class="circle">{selected && audio.status === 'playing' ? 'Ⅱ' : '▶'}</span>
      <span class="body">
        <span class="between"><strong>{channelName(r)}</strong><small>{age(clock.now, r)} ago</small></span>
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
{:else}
  {#if !loading && !failed}<p>No recordings found in this window.</p>{/if}
{/each}

{#if shown.length > limit}<button class="chip" onclick={() => (limit += 30)}>Show more</button>{/if}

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
</style>
