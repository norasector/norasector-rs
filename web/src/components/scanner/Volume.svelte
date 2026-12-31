<script lang="ts">
  import { tick } from 'svelte';
  import { getAudioState, setVolume } from '../../lib/webrtc/audio.svelte';
  import { maxVolume } from '../../lib/webrtc/volume';

  const audio = getAudioState();
  let open = $state(false);
  let button: HTMLButtonElement;
  let panel: HTMLDivElement;
  let slider: HTMLInputElement;
  const level = $derived(audio.volume === 0 ? 'Muted' : audio.volume + '%');

  async function toggle() {
    open = !open;
    if (open) {
      await tick();
      slider?.focus({ preventScroll: true });
    }
  }

  function dismiss(event: Event) {
    if (open && event.target instanceof Node && !button.contains(event.target) && !panel.contains(event.target))
      open = false;
  }

  function escape(event: KeyboardEvent) {
    if (open && event.key === 'Escape') {
      open = false;
      button.focus();
    }
  }
</script>

<svelte:window onpointerdown={dismiss} onfocusin={dismiss} onkeydown={escape} />

<button
  bind:this={button}
  class={['speaker', { highlight: open || audio.volume > 100 || audio.volume === 0 }]}
  aria-label="Volume"
  title="Volume · {level}"
  aria-expanded={open}
  aria-controls="volume-panel"
  onclick={toggle}
>
  <svg
    width="23"
    height="23"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="2"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <path d="M3 9h4l5-4v14l-5-4H3z" />
    {#if audio.volume === 0}
      <path d="m16 10 5 5m0-5-5 5" />
    {:else}
      <path d="M16 8.5a5 5 0 0 1 0 7" />
      {#if audio.volume >= 100}<path d="M19 5.5a9.2 9.2 0 0 1 0 13" />{/if}
    {/if}
  </svg>
</button>
<div bind:this={panel} hidden={!open} id="volume-panel">
  <div class="between">
    <label for="playback-volume">Volume <span aria-hidden="true">{level}</span></label>
    <button class="reset" onclick={() => setVolume(100)} aria-label="Reset volume to 100%">Reset</button>
  </div>
  <input
    bind:this={slider}
    id="playback-volume"
    type="range"
    min="0"
    max={maxVolume}
    step="5"
    value={audio.volume}
    style:--level={(audio.volume / maxVolume) * 100 + '%'}
    aria-valuetext={level}
    oninput={(event) => setVolume(event.currentTarget.valueAsNumber)}
  />
  {#if audio.boostUnavailable}
    <small role="status">Boost unavailable for this audio.</small>
  {/if}
</div>

<style>
  .speaker {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: 50%;
    flex: none;
  }
  .highlight, span, .reset {
    color: var(--scanner-accent);
  }
  .speaker[aria-expanded='true'] {
    background: var(--color-surface-elevated);
  }
  #volume-panel {
    position: absolute;
    z-index: 1;
    bottom: calc(100% + 8px);
    right: 10px;
    width: min(320px, 100% - 20px);
    padding: 3px 16px 8px;
    background: var(--color-surface-raised);
    border: 1px solid var(--color-border-light);
    border-radius: 16px;
    box-shadow: 0 6px 20px #0008;
    font-weight: 650;
  }
  span {
    margin-left: 4px;
    font-variant-numeric: tabular-nums;
  }
  .reset {
    min-height: 44px;
    font-size: 14px;
  }
  input {
    display: block;
    width: 100%;
    height: 44px;
    cursor: pointer;
    accent-color: var(--scanner-accent);
  }
  /* Mobile WebKit otherwise paints a nearly black, unfilled track. */
  @supports selector(input::-webkit-slider-thumb) {
    input {
      appearance: none;
      background: transparent;
    }
    input::-webkit-slider-runnable-track {
      height: 6px;
      border-radius: 6px;
      background: linear-gradient(to right, var(--scanner-accent) var(--level), #626262 var(--level));
    }
    input::-webkit-slider-thumb {
      appearance: none;
      margin-top: -7px;
      width: 20px;
      height: 20px;
      background: #fff;
      box-shadow: 0 1px 4px #0006;
      border-radius: 50%;
    }
  }
</style>
