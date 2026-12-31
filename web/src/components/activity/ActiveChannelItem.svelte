<script lang="ts">
  import { getAliasName } from '../../lib/state/talkers.svelte';
  import PatchLabel from '../scanner/PatchLabel.svelte';
  import AirHeld from '../scanner/AirHeld.svelte';
  import { useNow } from '../../lib/utils/channels.svelte';
  import type { TuneChannelHandler } from '../../lib/api/types';

  interface Props {
    channel: {
      tgid: number;
      system_id: number;
      name: string;
      department_name: string;
      last_seen_ms: number;
      source_id?: number;
    };
    ontunechannel?: TuneChannelHandler;
  }

  let { channel, ontunechannel }: Props = $props();
  const speaking = $derived(channel.last_seen_ms < 1000);
  const clock = useNow();
</script>


<button
  class={{ speaking }}
  disabled={!ontunechannel}
  aria-label="Tune to {channel.name}, {channel.department_name}"
  title="Talkgroup {channel.tgid}"
  onclick={() => ontunechannel?.({ system_id: Number(channel.system_id), tgid: channel.tgid, addOnly: true })}
>
  <span class="details">
    <strong>{channel.name}</strong>
    <AirHeld {channel} now={clock.now} />
    <PatchLabel {channel} />
    {#if channel.source_id && channel.last_seen_ms < 3000}
      <span class="source">{getAliasName(channel.system_id, channel.source_id) || '#' + channel.source_id}</span>
    {/if}
    <small>{channel.department_name} · {speaking ? 'Now' : Math.floor(channel.last_seen_ms / 1000) + 's ago'}</small>
  </span>
  <span class="tune"><span aria-hidden="true">+</span> Tune</span>
</button>

<style>
  button {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 10px 0;
    text-align: left;
    color: white;
    border-bottom: 1px solid var(--line, var(--color-border));
  }
  .details {
    flex: 1;
    min-width: 0;
    padding-left: 16px;
    position: relative;
    overflow-wrap: anywhere;
  }
  strong {
    display: block;
    font-size: 16px;
    font-weight: 650;
  }
  .source {
    display: block;
    font-size: 13px;
    color: var(--scanner-accent);
  }
  .details::before {
    content: '';
    position: absolute;
    left: 0;
    top: 7px;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: #525252;
  }
  .speaking strong, .tune {
    color: var(--scanner-accent);
  }
  .speaking .details::before {
    background: var(--color-accent-orange);
    box-shadow: 0 0 9px color-mix(in srgb, var(--color-accent-orange) 65%, transparent);
  }
  .tune {
    width: 80px;
    height: 44px;
    display: flex;
    justify-content: center;
    align-items: center;
    gap: 4px;
    border-radius: 12px;
    font-size: 13px;
    font-weight: 650;
    background: color-mix(in srgb, var(--color-accent-orange) 10%, transparent);
  }
  .tune span {
    font-size: 18px;
  }
  button:hover .tune, button:focus-visible .tune {
    background: color-mix(in srgb, var(--color-accent-orange) 18%, transparent);
  }
</style>
