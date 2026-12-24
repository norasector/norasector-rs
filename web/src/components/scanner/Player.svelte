<script lang="ts">
  import { getAudioState, finishReplay, togglePlay, seek } from '../../lib/webrtc/audio.svelte';
  import { getAppState } from '../../lib/state/app.svelte';
  import { getPlaybackState } from '../../lib/state/playback.svelte';
  import { connect, getConnectionState } from '../../lib/webrtc/connection.svelte';
  import PlayIcon from '../shared/icons/PlayIcon.svelte';
  import PauseIcon from '../shared/icons/PauseIcon.svelte';
  import { channelName, duration } from './model';

  let { count, subtitle, onchannels }: { count: number; subtitle: string; onchannels: () => void } = $props();
  const audio = getAudioState();
  const app = getAppState();
  const connection = getConnectionState();
  const map = getPlaybackState();
  const active = $derived(audio.status === 'playing' || audio.status === 'starting');
  const offline = $derived(!connection.dcConnected || !app.connected);
  const failed = $derived(!audio.clip && app.connectionState === 'failed');
  const status = $derived.by(() => {
    if (failed) return 'Retry connection';
    if (offline && !audio.clip) return 'Reconnecting…';
    if (audio.status === 'blocked') return 'Tap to listen';
    if (audio.status === 'error') return 'Audio failed · Retry';
    if (audio.status === 'starting') return 'Buffering…';
    if (audio.clip) return (active ? 'Replay' : 'Paused') + ' · ' + channelName(audio.clip);
    if (!active) return audio.livePaused ? 'Paused' : 'Tap to resume';
    return 'Listening · ' + count + (count === 1 ? ' channel' : ' channels');
  });
  $effect(() => {
    map.activeSystemId = audio.clip?.system_id ?? null;
    map.activeTgid = audio.clip?.tgid ?? null;
    if (navigator.mediaSession && typeof MediaMetadata !== 'undefined') {
      navigator.mediaSession.metadata = new MediaMetadata({
        title: audio.clip ? 'Replay · ' + channelName(audio.clip) : subtitle,
        artist: 'NoraSector',
        artwork: [
          { src: '/icons/norasector-512.png', sizes: '512x512', type: 'image/png' },
        ],
      });
    }
  });
</script>

<div class="player">
  <button
    class="transport"
    aria-label={failed ? status : active ? 'Pause' : 'Play'}
    onclick={() => (failed ? connect() : togglePlay())}
  >
    {#if active && !failed}<PauseIcon class="size-6" />{:else}<PlayIcon class="size-6" />{/if}
  </button>
  {#if audio.clip}
    <div class="details">
      <strong aria-live="polite">{status}</strong>
      <div class="seek">
        <input
          type="range"
          min="0"
          max={audio.duration || 1}
          step="0.1"
          value={audio.position}
          aria-label="Seek recording"
          oninput={(e) => seek(e.currentTarget.valueAsNumber)}
        />
        <small>{duration(audio.position)} / {duration(audio.duration)}</small>
      </div>
    </div>
  {:else}
    <button class="details" onclick={() => (failed ? connect() : togglePlay())}>
      <strong aria-live="polite">{status}</strong><small>{subtitle}</small>
    </button>
  {/if}
  {#if audio.clip}
    <button class="back" onclick={finishReplay}>
      {audio.livePaused ? 'End replay' : 'Go live'}
    </button>
  {:else}
    <button aria-label="Manage channels" onclick={onchannels}>
      <svg
        viewBox="0 0 24 24"
        width="24"
        height="24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
      >
        <path d="M3 7h4m5 0h9M3 17h9m5 0h4M8 4v6m8 4v6" />
      </svg>
    </button>
  {/if}
</div>

<style>
  .player {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 10px 15px;
    background: var(--color-surface);
    border-top: 1px solid var(--color-border-light);
  }
  .transport,
  .back {
    background: var(--color-accent-orange);
    color: #0a0a0a;
    font-weight: 700;
  }
  .transport {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: 50%;
  }
  .back {
    padding: 10px;
    white-space: nowrap;
    border-radius: 24px;
    font-size: 13px;
  }
  .details {
    flex: 1;
    min-width: 0;
    text-align: left;
    margin-left: 5px;
  }
  small,
  strong {
    display: block;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .seek {
    display: flex;
    gap: 7px;
    align-items: center;
  }
  .seek small {
    font-size: 11px;
    font-variant-numeric: tabular-nums;
  }
  @media (max-width: 360px) {
    .seek {
      display: grid;
      grid-template-columns: minmax(0, 1fr);
      gap: 0;
    }
    .seek input {
      width: 100%;
    }
  }
  input {
    accent-color: var(--scanner-accent);
    min-width: 0;
    flex: 1;
    height: 26px;
  }
</style>
