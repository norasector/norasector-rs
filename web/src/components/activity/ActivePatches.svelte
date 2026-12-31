<script lang="ts">
  import type { TuneChannelHandler } from '../../lib/api/types';
  import { getAppState } from '../../lib/state/app.svelte';
  import { isTuned } from '../../lib/state/activity.svelte';
  import { patchOverview } from '../../lib/state/patches.svelte';
  import { channelName, id } from '../scanner/model';
  import LinkIcon from '../shared/icons/LinkIcon.svelte';

  let { ontunechannel }: { ontunechannel: TuneChannelHandler } = $props();
  const app = getAppState();
  const patches = $derived(patchOverview());

  function systemName(system: number) {
    const name = app.systems.find(s => s.id === system)?.name;
    return name?.match(/\(([A-Z0-9-]+)\)$/)?.[1] ?? name ?? 'System ' + system;
  }
</script>

{#if patches.status === 'loading'}
  <p role="status">Checking for patches…</p>
{:else if patches.status === 'unavailable'}
  <p role="status">Patch status is unavailable. We’ll check again automatically.</p>
{:else if !patches.groups.length}
  <p role="status">No active patches reported. New patches will appear here automatically.</p>
{:else}
  <p>Tune to any one channel in a group to hear its shared calls.</p>
  {#each patches.groups as group (id(group[0]))}
    <section aria-label="Patch on {channelName(group[0])}">
      <h4>
        <LinkIcon class="size-4 shrink-0" />
        {systemName(group[0].system_id)} · {group.length} channels
      </h4>
      <ul>
        {#each group as channel, i (id(channel))}
          <li>
            <div>
              <strong>{channelName(channel)}</strong>
              <small>TG {channel.tgid}{i === 0 ? ' · Shared channel' : ''}</small>
            </div>
            {#if isTuned(channel.system_id, channel.tgid)}
              <span class="tuned">✓ Tuned</span>
            {:else}
              <button
                aria-label="Tune to {channelName(channel)}"
                onclick={() => ontunechannel({ ...channel, addOnly: true })}
              >+ Tune</button>
            {/if}
          </li>
        {/each}
      </ul>
    </section>
  {/each}
{/if}

<style>
  p, small {
    color: var(--color-text-secondary);
    font-size: 14px;
    line-height: 1.45;
  }
  section {
    margin-top: 14px;
    padding: 0 13px;
    background: var(--color-surface-raised);
    border: 1px solid var(--color-border-light);
    border-radius: 14px;
    overflow-wrap: anywhere;
  }
  h4, li {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  h4 {
    color: #99dfd7;
    padding: 10px 0;
    font-size: 13px;
    font-weight: 650;
  }
  li {
    justify-content: space-between;
    border-top: 1px solid var(--color-border);
    padding: 9px 0;
  }
  strong { font-size: 15px; font-weight: 650; }
  small { display: block; font-size: 12px; font-variant-numeric: tabular-nums; }
  .tuned, button {
    flex: none;
    width: 74px;
    text-align: center;
    font-size: 13px;
    font-weight: 650;
  }
  .tuned { color: #99dfd7; }
  button {
    min-height: 44px;
    border-radius: 12px;
    color: var(--scanner-accent);
    background: #f973161a;
    cursor: pointer;
    touch-action: manipulation;
  }
  button:hover, button:focus-visible { background: #f9731633; }
</style>
