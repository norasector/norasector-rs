<script lang="ts">
  import { heldSince } from '../../lib/state/patches.svelte';
  import { channelName, duration, type Channel } from './model';

  let { channel, now, named = false }: { channel: Channel; now: number; named?: boolean } = $props();
  const since = $derived(heldSince(channel, now));
  const age = $derived(since === undefined ? 0 : Math.max(0, Math.max(now, Date.now()) - since));
</script>

{#if since !== undefined}
  <span class="air-held" title="Repeated marker tones indicate restricted radio traffic. Time since the first marker.">
    <span class="mark" aria-hidden="true"></span>
    <span>{#if named}{channelName(channel)}{' · '}{/if}<strong>Air held</strong> · {duration(age / 1000)}</span>
  </span>
{/if}

<style>
  .air-held {
    display: flex;
    align-items: center;
    gap: 6px;
    color: #ff9995;
    font-size: 13px;
    line-height: 20px;
    font-variant-numeric: tabular-nums;
    font-weight: 500;
    text-align: left;
    overflow-wrap: anywhere;
  }
  .mark {
    width: 12px;
    height: 3px;
    flex: none;
    border-radius: 2px;
    background: currentColor;
  }
  strong { font-weight: 700; }
</style>
