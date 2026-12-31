<script lang="ts">
  import { slide } from 'svelte/transition';
  import ChevronIcon from '../shared/icons/ChevronIcon.svelte';
  import RecordingsIcon from '../shared/icons/RecordingsIcon.svelte';
  import PinButton from '../scanner/PinButton.svelte';
  import PatchLabel from '../scanner/PatchLabel.svelte';
  import AirHeld from '../scanner/AirHeld.svelte';
  import {
    getActivityState,
    isTuned,
    getLastSeenMs,
    hasSeededLastSeen,
  } from '../../lib/state/activity.svelte';
  import type { TuneChannelHandler } from '../../lib/api/types';

  interface Props {
    now: number;
    name: string;
    channels: Array<{ system_id: number; tgid: number; name: string }>;
    ontunechannel?: TuneChannelHandler;
    onopenrecordings?: (channel: { system_id: number; tgid: number }) => void;
    forceOpen?: boolean;
  }

  let { now, name, channels, ontunechannel, onopenrecordings, forceOpen = false }: Props = $props();

  const activity = getActivityState();
  let isOpen = $state(false);
  let expanded = $derived(isOpen || forceOpen);

  function formatLastSeen(ms: number): string {
    const secs = Math.floor(ms / 1000);
    if (secs < 1) return 'now';
    if (secs < 60) return `${secs}s ago`;
    const mins = Math.floor(secs / 60);
    if (mins < 60) return `${mins}m ago`;
    const hrs = Math.floor(mins / 60);
    return `${hrs}h ago`;
  }
</script>

<section>
  <button class="department" aria-expanded={expanded} disabled={forceOpen} onclick={() => (isOpen = !isOpen)}>
    <span>{name}</span>
    <small>{channels.length}</small>
    <ChevronIcon direction={expanded ? 'down' : 'right'} class="size-4 shrink-0 text-neutral-400" />
  </button>
  {#if expanded}
    <div transition:slide={{ duration: 160 }}>
      {#each channels as channel (channel.tgid)}
        {const tuned = $derived(isTuned(channel.system_id, channel.tgid))}
        {const speaking = $derived(
          activity.isTransmitting &&
          activity.activeChannel.system_id === channel.system_id &&
          activity.activeChannel.tgid === channel.tgid
        )}
        {const lastMs = $derived(getLastSeenMs(channel.system_id, channel.tgid, now))}
        <div class={['row', { speaking }]}>
          <button
            class="tune"
            aria-pressed={tuned}
            onclick={() =>
              ontunechannel?.({ system_id: channel.system_id, tgid: channel.tgid, addOnly: !tuned })}
          >
            <span class="indicator"></span>
            <span>
              <span>{channel.name}</span>
              <AirHeld {channel} {now} />
              <PatchLabel {channel} />
              {#if speaking}<small>On air</small>
              {:else if lastMs !== null}<small>{formatLastSeen(lastMs)}</small>
              {:else if hasSeededLastSeen()}<small>No traffic in 7 days</small>{/if}
            </span>
          </button>
          {#if tuned}<PinButton {channel} />{/if}
          {#if onopenrecordings}
            <button
              class="history"
              aria-label="Recordings for {channel.name}"
              title="Recordings"
              onclick={() => onopenrecordings?.({ system_id: channel.system_id, tgid: channel.tgid })}
            >
              <RecordingsIcon class="size-5" />
            </button>
          {/if}
        </div>
      {/each}
    </div>
  {/if}
</section>

<style>
  section {
    border-bottom: 1px solid var(--color-border);
  }
  .department,
  .row,
  .tune {
    display: flex;
    align-items: center;
    text-align: left;
  }
  .department {
    width: 100%;
    min-height: 52px;
    gap: 10px;
    font-size: 16px;
    font-weight: 650;
  }
  .department small {
    margin-left: auto;
    font-weight: 400;
  }
  .row {
    border-top: 1px solid var(--color-border);
    min-height: 56px;
  }
  .tune {
    flex: 1;
    min-width: 0;
    padding: 9px 0;
    gap: 12px;
    min-height: 48px;
    overflow-wrap: anywhere;
  }
  .indicator {
    width: 16px;
    height: 16px;
    flex: none;
    border-radius: 50%;
    border: 2px solid #737373;
  }
  [aria-pressed='true'] {
    color: var(--scanner-accent);
  }
  [aria-pressed='true'] .indicator {
    border: 5px solid var(--color-accent-orange);
  }
  .tune small {
    display: block;
  }
  .history {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    color: #b0b0b0;
  }
  .history:hover,
  .speaking small {
    color: var(--scanner-accent);
  }
  .speaking .indicator {
    background: var(--scanner-accent);
    box-shadow: 0 0 8px #f9731699;
  }
</style>
