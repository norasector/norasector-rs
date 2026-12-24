<script lang="ts">
  import { getActivityState } from '../../lib/state/activity.svelte';
  import { setPriority } from '../../lib/webrtc/connection.svelte';
  import { channelName, id, type Channel } from './model';

  let { channel, fullHeight = false }: { channel: Channel; fullHeight?: boolean } = $props();
  const activity = getActivityState();
  const pinned = $derived(id(activity.priorityChannel) === id(channel));
</script>

<button
  class:pinned
  class:fullHeight
  aria-label="Pin {channelName(channel)} for priority audio"
  aria-pressed={pinned}
  title="{pinned ? 'Unpin' : 'Pin'} {channelName(channel)} for priority audio"
  onclick={(event) => {
    event.stopPropagation();
    setPriority(pinned ? { system_id: 0, tgid: 0 } : { system_id: channel.system_id, tgid: channel.tgid });
  }}
>
  <svg
    width="21"
    height="21"
    viewBox="0 0 24 24"
    fill={pinned ? 'currentColor' : 'none'}
    stroke="currentColor"
    stroke-width="1.9"
    stroke-linejoin="round"
    stroke-linecap="round"
    aria-hidden="true"
  >
    <path d="M7 3h10l-2 3v5l4 4v1H5v-1l4-4V6zM12 16v6" />
  </svg>
</button>

<style>
  button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-height: 44px;
    width: 44px;
    flex: none;
    color: #a3a3a3;
    border-radius: 10px;
  }
  .fullHeight {
    grid-column: 2;
    grid-row: 1 / 3;
    align-self: stretch;
    border-left: 1px solid var(--line);
    border-radius: 0;
  }
  button:not(.pinned) svg {
    transform: rotate(32deg);
  }
  button:hover,
  .pinned {
    color: var(--scanner-accent);
  }
  .pinned {
    background: color-mix(in srgb, var(--color-accent-orange) 6%, transparent);
  }
</style>
