<script lang="ts">
  import { getAppState } from '../../lib/state/app.svelte';
  import { channelName } from '../scanner/model';
  import { useNow } from '../../lib/utils/channels.svelte';
  import DepartmentGroup from './DepartmentGroup.svelte';
  import type { TuneChannelHandler } from '../../lib/api/types';

  interface Props {
    ontunechannel?: TuneChannelHandler;
    onopenrecordings?: (channel: { system_id: number; tgid: number }) => void;
  }

  let { ontunechannel, onopenrecordings }: Props = $props();

  const clock = useNow();
  const appState = getAppState();

  let search = $state('');

  let departments = $derived.by(() => {
    const q = search.toLowerCase().trim();
    const result: Array<{
      name: string;
      channels: Array<{ system_id: number; tgid: number; name: string }>;
    }> = [];
    for (const sys of appState.systems) {
      for (const [deptName, dept] of Object.entries(sys.departments)) {
        const allChannels = dept.channels.map((ch) => ({ system_id: sys.id, tgid: ch.tgid, name: ch.name }));
        const channels = q
          ? allChannels.filter((ch) =>
              [ch.name, channelName(ch), deptName, String(ch.tgid)].some((label) =>
                label.toLowerCase().includes(q),
              ),
            )
          : allChannels;
        if (channels.length > 0) {
          result.push({ name: deptName, channels });
        }
      }
    }
    return result.sort((a, b) => a.name.localeCompare(b.name));
  });

  let forceOpen = $derived(search.trim().length > 0);
</script>

<div data-tour="channel-browser">
  <div class="py-2 sticky top-0 bg-[#0a0a0a] z-10">
    <input
      type="search"
      aria-label="Search channels"
      bind:value={search}
      placeholder="Search channels..."
      class="w-full px-3 py-3 text-base rounded-xl bg-surface-raised border border-border text-text-primary placeholder:text-text-muted focus:outline-none focus:border-accent-orange transition-colors"
    />
  </div>
  {#each departments as dept}
    <DepartmentGroup
      now={clock.now}
      name={dept.name}
      channels={dept.channels}
      {ontunechannel}
      {onopenrecordings}
      {forceOpen}
    />
  {/each}
  {#if departments.length === 0 && search.trim()}
    <div class="px-4 py-6 text-center text-text-muted text-sm">No channels found</div>
  {/if}
</div>
