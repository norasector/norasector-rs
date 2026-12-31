<script lang="ts">
  import { channelName } from '../scanner/model';
  import ActiveChannelItem from './ActiveChannelItem.svelte';
  import { getActivityState, isTuned, getLastSeenMs } from '../../lib/state/activity.svelte';
  import { getAppState } from '../../lib/state/app.svelte';
  import { liveGroup } from '../../lib/state/patches.svelte';
  import { getChannelFallback, useNow } from '../../lib/utils/channels.svelte';
  import type { TuneChannelHandler } from '../../lib/api/types';

  interface Props {
    ontunechannel?: TuneChannelHandler;
  }

  let { ontunechannel }: Props = $props();

  const activity = getActivityState();
  const clock = useNow();
  const appState = getAppState();

  // Track insertion order for stable sorting — plain variables, not $state,
  // because they're mutated during $derived computation.
  let orderMap = new Map<string, number>();
  let orderIdx = 0;

  let activeChannels = $derived.by(() => {
    const items = activity.activityItems;
    const now = Math.max(clock.now, Date.now());
    const sysMap = appState.systemByTGID;
    const result: Array<{
      tgid: number;
      system_id: number;
      name: string;
      department_name: string;
      last_seen_ms: number;
      source_id?: number;
      order: number;
    }> = [];

    const shown = new Set(items.filter(c => isTuned(c.system_id, c.tgid)).map(liveGroup));
    for (const item of items) {
      // Skip old activity
      const elapsed = getLastSeenMs(item.system_id, item.tgid, now) ?? item.last_seen_ms;
      if (elapsed >= 5000) continue;
      const group = liveGroup(item);
      if (shown.has(group)) continue;
      shown.add(group);

      const chanInfo = getChannelFallback(sysMap, item.system_id, item.tgid);

      const key = item.system_id + '-' + item.tgid;
      if (!orderMap.has(key)) {
        orderMap.set(key, ++orderIdx);
      }

      result.push({
        tgid: item.tgid,
        system_id: item.system_id,
        name: channelName(item),
        department_name: chanInfo.department_name,
        last_seen_ms: elapsed,
        source_id: item.source_id,
        order: orderMap.get(key)!,
      });
    }

    return result.sort((a, b) => b.order - a.order);
  });
</script>

<section data-tour="active-channels">
  <div class="between">
    <h2>Active channels</h2>
    {#if activeChannels.length}<small>Tap to tune</small>{/if}
  </div>
  {#each activeChannels as channel (channel.order)}
    <ActiveChannelItem {channel} {ontunechannel} />
  {:else}
    <small>{appState.connected ? 'No other channels active right now' : 'Connecting…'}</small>
  {/each}
</section>

<style>
  section {
    margin-top: 18px;
    padding-bottom: 12px;
  }
  .between {
    min-height: 36px;
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
</style>
