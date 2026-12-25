<script lang="ts">
  import { incidentSymbols } from './incidentSymbols';
  import { region } from '../../lib/api/systems';
  import { getIncidentsState } from '../../lib/state/incidents.svelte';
  import { getAircraftState } from '../../lib/state/aircraft.svelte';

  interface Props {
    zones: boolean;
    live: boolean;
    ended: boolean;
    aircraft: boolean;
    zoom: number;
    minZoom: number;
    maxZoom: number;
    changeZoom: (step: number) => void;
    reset: () => void;
  }
  let {
    zones = $bindable(), live = $bindable(), ended = $bindable(), aircraft = $bindable(),
    zoom, minZoom, maxZoom, changeZoom, reset,
  }: Props = $props();
  const incidents = getIncidentsState();
  const flights = getAircraftState();
  const hasZones = Object.values(region.layers).some(names => names.length);
  const active = $derived(incidents.incidents.filter(i => i.active).length);
  let panel: HTMLDetailsElement;
  let toggle: HTMLElement;
</script>

<svelte:window
  onpointerdown={e => { if (!panel.contains(e.target as Node)) panel.open = false; }}
  onkeydown={e => {
    if (e.key === 'Escape' && panel.open) {
      panel.open = false;
      toggle.focus();
    }
  }}
/>

<details class="layers" bind:this={panel}>
  <summary bind:this={toggle} aria-label="Map layers">
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="m12 3 10 5-10 5L2 8zM2 12l10 5 10-5M2 16l10 5 10-5" />
    </svg>
    Layers
    <svg class="chevron" viewBox="0 0 16 16" aria-hidden="true"><path d="m4 6 4 4 4-4"/></svg>
  </summary>
  <div class="options">
    {#if hasZones}
      <label><input type="checkbox" bind:checked={zones} />Radio zones</label>
    {/if}
    <label><input type="checkbox" bind:checked={live} />Active incidents<span>{active}</span></label>
    <label><input type="checkbox" bind:checked={ended} />Ended incidents<span>{incidents.incidents.length - active}</span></label>
    <label><input type="checkbox" bind:checked={aircraft} />Aircraft<span>{flights.aircraft.length}</span></label>
    {#if live || ended}
      <ul class="symbols" aria-label="Incident symbols">
        {#each Object.values(incidentSymbols) as symbol}
          <li>
            <svg aria-hidden="true" viewBox="0 0 24 24">
              <path d={symbol.d} fill={symbol.fill} stroke="none" />
            </svg>
            {symbol.label}
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</details>

<div class="navigation">
  <button type="button" title="Zoom in" aria-label="Zoom in" disabled={zoom >= maxZoom} onclick={() => changeZoom(1)}>
    <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12h14M12 5v14"/></svg>
  </button>
  <button type="button" title="Zoom out" aria-label="Zoom out" disabled={zoom <= minZoom} onclick={() => changeZoom(-1)}>
    <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12h14"/></svg>
  </button>
  <button type="button" title="Recenter on {region.name}" aria-label="Recenter map" onclick={reset}>
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <circle cx="12" cy="12" r="7"/><circle cx="12" cy="12" r="2" fill="currentColor" stroke="none"/>
      <path d="M12 2v3m0 14v3M2 12h3m14 0h3"/>
    </svg>
  </button>
</div>

{#if hasZones && zones}
  <ul class="key" aria-label="Radio zone colors">
    <li style="--swatch:var(--tuned)">Tuned</li>
    <li style="--swatch:var(--traffic)">Traffic</li>
    <li style="--swatch:var(--live)">On air</li>
    <li style="--swatch:var(--replay)">Replay</li>
  </ul>
{/if}

<style>
  .layers, .navigation, .key {
    position: absolute;
    z-index: 1;
    color: #e5edf2;
    font: 550 13px/1.2 system-ui, sans-serif;
    background: rgb(20 27 33 / 96%);
    border: 1px solid #ffffff30;
    box-shadow: 0 2px 7px #0004;
    border-radius: 11px;
    overflow: hidden;
  }
  .layers, .navigation { top: 14px; }
  .layers { left: 14px; }
  .navigation { right: 14px; }
  button, summary, label {
    height: 40px;
    display: flex;
    align-items: center;
    gap: 9px;
    cursor: pointer;
    touch-action: manipulation;
  }
  button { width: 40px; justify-content: center; }
  button + button { border-top: 1px solid #ffffff24; }
  button:disabled { color: #738593; cursor: default; }
  summary { padding: 0 12px; list-style: none; }
  summary::-webkit-details-marker { display: none; }
  svg {
    width: 19px; height: 19px; fill: none; stroke: currentColor;
    stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round;
  }
  .chevron { width: 14px; margin-left: auto; }
  details[open] .chevron { transform: rotate(180deg); }
  .options { padding: 4px 0; border-top: 1px solid #ffffff24; }
  label { padding: 0 14px; min-width: 205px; }
  input { width: 16px; height: 16px; accent-color: var(--tuned); cursor: pointer; }
  label span { margin-left: auto; color: #a7bfce; font-variant-numeric: tabular-nums; }
  @media (hover:hover) {
    button:enabled:hover, summary:hover, label:hover { background: #ffffff12; }
  }
  :is(button,summary):focus-visible, label:focus-within { outline: 2px solid var(--tuned); outline-offset: -3px; }
  .key {
    left: 14px; bottom: 16px; display: flex; flex-wrap: wrap; gap: 14px;
    max-width: calc(100% - 28px); padding: 9px 12px; font-size: 12px; pointer-events: none;
  }
  .symbols {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px 14px;
    padding: 14px;
    border-top: 1px solid #ffffff24;
    color: #cfdae1;
    font-size: 12px;
  }
  .symbols svg { width: 16px; height: 16px; }
  li { display: flex; gap: 6px; align-items: center; }
  .key li::before {
    content: ''; width: 10px; height: 10px; border-radius: 3px;
    border: 1.5px solid var(--swatch);
    background: color-mix(in srgb, var(--swatch) 30%, transparent);
  }
  @container (width < 560px) {
    .key { bottom: 26px; font-size: 11px; gap: 10px; }
    li { gap: 4px; }
  }
  @container (height < 420px) {
    .key { display: none; }
    .options { max-height: calc(100cqh - 80px); overflow: auto; }
  }
</style>
