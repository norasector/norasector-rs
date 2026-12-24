<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { Incident, TuneChannelHandler } from '../../lib/api/types';

  interface Props {
    desktop: boolean;
    children: Snippet;
    ontunechannel: TuneChannelHandler;
    onopenrecordings: (channel: { system_id: number; tgid: number }, incident?: Incident) => void;
  }

  let { desktop, children, ontunechannel, onopenrecordings }: Props = $props();

  const minimum = 360;
  let width = $state(800);
  let preferred = $state(420);
  let maximum = $derived(Math.min(600, Math.floor(width / 2)));
  let sidebar = $derived(Math.min(preferred, maximum));
  let retry = $state(0);

  function resize(value: number) {
    preferred = Math.max(minimum, Math.min(value, maximum));
  }

  function resizeByKey(event: KeyboardEvent) {
    switch (event.key) {
      case 'ArrowLeft': resize(sidebar - 16); break;
      case 'ArrowRight': resize(sidebar + 16); break;
      case 'Home': resize(minimum); break;
      case 'End': resize(maximum); break;
      default: return;
    }
    event.preventDefault();
  }
</script>

<div class="layout" bind:clientWidth={width}>
  <!-- Keep the scanner and its audio mounted when the window crosses the breakpoint. -->
  <div id="scanner" style:width={desktop ? sidebar + 'px' : '100%'}>
    {@render children()}
  </div>
  {#if desktop}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions (focusable window splitter) -->
    <div
      role="separator"
      tabindex="0"
      aria-label="Scanner width"
      aria-controls="scanner"
      aria-orientation="vertical"
      aria-valuemin={minimum}
      aria-valuemax={maximum}
      aria-valuenow={sidebar}
      aria-valuetext="{sidebar} pixels"
      onkeydown={resizeByKey}
      onpointerdown={(event) => {
        if (event.button === 0) event.currentTarget.setPointerCapture(event.pointerId);
      }}
      onpointermove={(event) => {
        const grip = event.currentTarget;
        if (grip.hasPointerCapture(event.pointerId)) {
          resize(event.clientX - grip.parentElement!.getBoundingClientRect().left);
        }
      }}
    ></div>
    <div class="map">
      {#key retry}
        {#await import('../map/MapContainer.svelte')}
          <span role="status">Loading map…</span>
        {:then module}
          <module.default
            {ontunechannel}
            onplayrecordings={({ channel, incident }) => onopenrecordings(channel, incident)}
          />
        {:catch}
          <button onclick={() => retry++}>Map unavailable. Retry</button>
        {/await}
      {/key}
    </div>
  {/if}
</div>

<style>
  .layout {
    display: flex;
    height: 100%;
    min-height: 0;
  }
  #scanner {
    min-width: 0;
    min-height: 0;
  }
  [role="separator"] {
    display: grid;
    place-items: center;
    flex: 0 0 10px;
    background: #15263a;
    cursor: col-resize;
    touch-action: none;
    user-select: none;
  }
  [role="separator"]::after {
    content: '';
    width: 3px;
    height: 36px;
    border-radius: 3px;
    background: #607791;
  }
  [role="separator"]:is(:hover, :focus-visible, :active)::after {
    background: #73e6d1;
  }
  .map {
    flex: 1;
    min-width: 0;
    display: grid;
    place-items: center;
    isolation: isolate;
    color: #afc2d9;
  }
  button {
    padding: 12px;
    color: #73e6d1;
    cursor: pointer;
  }
</style>
