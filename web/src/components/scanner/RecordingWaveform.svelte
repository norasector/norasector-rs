<script module lang="ts">
  // Only keep the small SVG outlines, never the decoded audio buffers.
  const outlines = new Map<string, string>();
</script>

<script lang="ts">
  import { getAudioState, seek } from '../../lib/webrtc/audio.svelte';
  import { getActivityState } from '../../lib/state/activity.svelte';

  const audio = getAudioState();
  const activity = getActivityState();
  let path = $state('');
  let playhead = $state(0);

  // Use the actual positive and negative peaks in each slice of the clip.
  function outline(samples: Float32Array) {
    const bins = 48;
    let d = 'M0 24';
    for (let i = 0; i < bins; i++) {
      const end = Math.floor(((i + 1) * samples.length) / bins);
      let high = 0;
      let low = 0;
      for (let j = Math.floor((i * samples.length) / bins); j < end; j++) {
        high = Math.max(high, samples[j]);
        low = Math.min(low, samples[j]);
      }
      const top = 24 - Math.round(22 * Math.sqrt(Math.min(1, high)));
      const bottom = 24 + Math.round(22 * Math.sqrt(Math.min(1, -low)));
      const x = i * 6;
      d += ` S${x + 1} ${top} ${x + 2} ${top} S${x + 3} ${bottom} ${x + 5} ${bottom}`;
    }
    return d;
  }

  $effect(() => {
    const url = audio.clip?.file_url;
    path = url ? outlines.get(url) ?? '' : '';
    if (!url || path) return;
    const data = audio.clipData;
    if (!data) return;
    let disposed = false;
    async function load(blob: Blob, key: string) {
      const bytes = await blob.arrayBuffer();
      if (disposed) return;
      const decoder = new OfflineAudioContext(1, 1, 8000);
      const buffer = await decoder.decodeAudioData(bytes);
      if (disposed) return;
      path = outline(buffer.getChannelData(0));
      if (outlines.size >= 32) outlines.delete(outlines.keys().next().value!);
      outlines.set(key, path);
    }
    // Codec failures leave the normal recording controls available.
    load(data, url).catch(() => {});
    return () => { disposed = true; };
  });

  $effect(() => {
    if (!activity.visible) return;
    const duration = audio.duration;
    if (!duration || !path || audio.status !== 'playing' || matchMedia('(prefers-reduced-motion: reduce)').matches) {
      playhead = duration ? audio.position / duration : 0;
      return;
    }
    function tick() {
      playhead = Math.min(1, audio.replayTime / duration);
    }
    tick();
    const timer = setInterval(tick, 1000 / 30);
    return () => clearInterval(timer);
  });
</script>

<div class="recording-wave" style:--played={playhead * 100 + '%'}>
  {#if path}
    <svg viewBox="0 0 288 48" preserveAspectRatio="none" aria-hidden="true">
      <path d={path} />
      <path d={path} class="played" />
    </svg>
  {:else}
    <div class="baseline"></div>
  {/if}
  <div class="cursor"></div>
  <input type="range" min="0" max={audio.duration || 1} step="0.01" value={audio.position}
    aria-label="Seek on recording waveform" oninput={(e) => seek(e.currentTarget.valueAsNumber)} />
</div>

<style>
  .recording-wave, svg, input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }
  input { opacity: 0; cursor: pointer; margin: 0; }
  .recording-wave:has(input:focus-visible) { outline: 1px solid var(--scanner-accent); outline-offset: -1px; }
  path {
    fill: none;
    stroke: #939393;
    stroke-width: 1.3;
    vector-effect: non-scaling-stroke;
    stroke-linecap: round;
  }
  .played {
    stroke: var(--scanner-accent);
    clip-path: inset(0 calc(100% - var(--played)) 0 0);
  }
  .cursor {
    position: absolute;
    left: min(var(--played), 100% - 2px);
    inset-block: 2px;
    width: 2px;
    background: var(--scanner-accent);
  }
  .baseline { position: absolute; top: 50%; width: 100%; height: 1px; background: #777; }
</style>
