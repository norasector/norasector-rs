<script lang="ts">
  import { onDestroy } from 'svelte';
  import PlayIcon from './icons/PlayIcon.svelte';
  import PauseIcon from './icons/PauseIcon.svelte';
  import DownloadIcon from './icons/DownloadIcon.svelte';

  interface Props {
    src?: string;
    autoplay?: boolean;
    playing?: boolean;
    currentTime?: number;
    duration?: number;
    fileUrl?: string;
    onended?: () => void;
    onplay?: () => void;
    onpause?: () => void;
  }

  let {
    src,
    autoplay = false,
    playing: staticPlaying,
    currentTime: staticCurrentTime,
    duration: staticDuration,
    fileUrl,
    onended,
    onplay,
    onpause,
  }: Props = $props();

  let audioEl = $state<HTMLAudioElement | undefined>();
  let isPlaying = $state(false);
  let currentTime = $state(0);
  let duration = $state(0);
  let rafId = 0;

  // If static props are provided, use those; otherwise use internal state
  let displayPlaying = $derived(staticPlaying !== undefined ? staticPlaying : isPlaying);
  let displayCurrentTime = $derived(staticCurrentTime !== undefined ? staticCurrentTime : currentTime);
  let displayDuration = $derived(staticDuration !== undefined ? staticDuration : duration);
  let displayFileUrl = $derived(fileUrl !== undefined ? fileUrl : src || '');
  let isLive = $derived(src !== undefined);

  function updateTime() {
    if (audioEl && !audioEl.paused) {
      currentTime = audioEl.currentTime;
      rafId = requestAnimationFrame(updateTime);
    }
  }

  function startRaf() {
    cancelAnimationFrame(rafId);
    rafId = requestAnimationFrame(updateTime);
  }

  function stopRaf() {
    cancelAnimationFrame(rafId);
    if (audioEl) currentTime = audioEl.currentTime;
  }

  onDestroy(() => cancelAnimationFrame(rafId));

  function togglePlay() {
    if (!audioEl) return;
    if (audioEl.paused) {
      audioEl.play().catch(() => {});
    } else {
      audioEl.pause();
    }
  }

  function seek(e: MouseEvent) {
    if (!audioEl || !duration) return;
    const bar = e.currentTarget as HTMLElement;
    const rect = bar.getBoundingClientRect();
    const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    audioEl.currentTime = ratio * duration;
    currentTime = audioEl.currentTime;
  }

  function formatTime(secs: number): string {
    if (!isFinite(secs)) return '0:00';
    const m = Math.floor(secs / 60);
    const s = Math.floor(secs % 60);
    return `${m}:${s.toString().padStart(2, '0')}`;
  }

  let progress = $derived(displayDuration ? Math.min(100, (displayCurrentTime / displayDuration) * 100) : 0);

  let playOnLoad = false;
  let prevSrc = '';

  // Reset state when src changes to avoid stale progress/duration
  $effect(() => {
    if (src !== prevSrc) {
      prevSrc = src ?? '';
      currentTime = 0;
      duration = 0;
      cancelAnimationFrame(rafId);
      isPlaying = false;
    }
  });

  export function pause() {
    audioEl?.pause();
  }

  export function play() {
    if (audioEl && audioEl.readyState >= 2) {
      audioEl.play().catch(() => {});
    } else {
      playOnLoad = true;
    }
  }

  export function getAudioElement(): HTMLAudioElement | undefined {
    return audioEl;
  }
</script>

{#if isLive}
  <audio
    {src}
    {autoplay}
    bind:this={audioEl}
    onended={() => { currentTime = duration; onended?.(); }}
    onplay={() => { isPlaying = true; startRaf(); onplay?.(); }}
    onpause={() => { isPlaying = false; stopRaf(); onpause?.(); }}
    onloadedmetadata={() => { duration = audioEl?.duration || 0; if (playOnLoad) { playOnLoad = false; audioEl?.play().catch(() => {}); } }}
    ondurationchange={() => { duration = audioEl?.duration || 0; }}
  ></audio>
{/if}

<div class="flex items-center gap-2">
  <!-- Play/pause -->
  <button
    class="shrink-0 w-8 h-8 flex items-center justify-center rounded-full bg-accent-orange text-black hover:bg-orange-600 transition-colors"
    onclick={isLive ? togglePlay : undefined}
    aria-label={displayPlaying ? 'Pause' : 'Play'}
  >
    {#if displayPlaying}
      <PauseIcon />
    {:else}
      <PlayIcon class="w-4 h-4 ml-0.5" />
    {/if}
  </button>

  <!-- Progress bar -->
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="flex-1 h-2 rounded-full bg-neutral-700 relative group {isLive ? 'cursor-pointer' : ''}"
    onclick={isLive ? seek : undefined}
  >
    <div
      class="absolute inset-y-0 left-0 rounded-full bg-accent-orange transition-[width] duration-75 ease-linear"
      style:width="{progress}%"
    ></div>
    {#if isLive}
      <div
        class="absolute top-1/2 -translate-y-1/2 w-3 h-3 rounded-full bg-white shadow-md opacity-0 group-hover:opacity-100 transition-opacity"
        style:left="{progress}%"
      ></div>
    {:else}
      <div
        class="absolute top-1/2 -translate-y-1/2 w-3 h-3 rounded-full bg-white shadow-md"
        style:left="{progress}%"
      ></div>
    {/if}
  </div>

  <!-- Time -->
  <span class="text-xs text-text-muted tabular-nums shrink-0">
    {formatTime(displayCurrentTime)} / {formatTime(displayDuration)}
  </span>

  <!-- Download -->
  {#if displayFileUrl}
    <a
      href={displayFileUrl}
      target="_blank"
      class="shrink-0 p-1 text-text-secondary hover:text-text-primary transition-colors"
      title="Download"
    >
      <DownloadIcon />
    </a>
  {/if}
</div>
