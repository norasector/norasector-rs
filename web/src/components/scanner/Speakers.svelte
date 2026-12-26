<script lang="ts">
  import { speakerLabel } from '../../lib/site';
  import { getAliasName } from '../../lib/state/talkers.svelte';
  import type { Recording } from '../../lib/api/types';
  import MicrophoneIcon from '../shared/icons/MicrophoneIcon.svelte';

  let {
    system,
    recording,
    live,
    channel,
    position,
    onfilter,
  }: {
    system: number;
    recording?: Recording;
    live?: number;
    channel?: string;
    position?: number;
    onfilter: (src: number) => void;
  } = $props();

  let strip = $state<HTMLDivElement>();
  const turns = $derived(recording?.speakers ?? []);
  const sources = $derived(
    [...new Set(live ? [live] : [...turns.map((s) => s.src), ...(recording?.source_ids ?? [])])].filter(
      (src) => src > 0,
    ),
  );
  const current = $derived.by(() => {
    if (live) return live;
    if (position === undefined) return;
    if (!turns.length && sources.length === 1) return sources[0];
    for (let i = turns.length - 1; i >= 0; i--) {
      if (turns[i].pos <= position) return turns[i].src;
    }
  });

  // Keep the speaking radio visible when a long recording has more badges
  // than fit on a phone. Scroll only the strip, never the whole page.
  $effect(() => {
    const row = strip;
    const src = current;
    if (!row || !src || live) return;
    const button = row.querySelector<HTMLButtonElement>(`[data-radio="${src}"]`);
    if (!button) return;
    const bounds = row.getBoundingClientRect();
    const badge = button.getBoundingClientRect();
    if (badge.left < bounds.left) row.scrollLeft += badge.left - bounds.left;
    else if (badge.right > bounds.right) row.scrollLeft += badge.right - bounds.right;
  });
</script>

{#if sources.length}
  <div bind:this={strip} class={['speakers', { live: !!live }]}>
    {#each sources as src (src)}
      {const alias = $derived(turns.find((s) => s.src === src && s.tag)?.tag || getAliasName(system, src))}
      {const name = $derived(speakerLabel(alias, channel))}
      {const emergency = $derived(turns.some((s) => s.src === src && s.emergency))}
      <button
        data-radio={src}
        class={{ emergency }}
        aria-current={current === src ? 'true' : undefined}
        aria-label="Filter recordings by speaker {name || '#' + src}{emergency ? ' (emergency)' : ''}"
        onclick={() => onfilter(src)}
      >
        <MicrophoneIcon class="w-4 h-4 shrink-0" />
        {#if emergency}SOS{/if}
        {#if name}<strong>{name}</strong>{:else}<span>#{src}</span>{/if}
      </button>
    {/each}
  </div>
{/if}

<style>
  .speakers {
    display: flex;
    gap: 6px;
    overflow-x: auto;
    min-width: 0;
    scrollbar-width: none;
  }
  button {
    display: flex;
    align-items: center;
    flex: none;
    max-width: 100%;
    gap: 5px;
    padding: 0 9px;
    height: 32px;
    color: var(--scanner-accent);
    background: color-mix(in srgb, var(--color-accent-orange) 8%, transparent);
    border-radius: 9px;
    font-size: 13px;
    white-space: nowrap;
  }
  strong {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  button[aria-current] {
    background: color-mix(in srgb, var(--color-accent-orange) 16%, transparent);
    box-shadow: inset 0 0 0 1px currentColor;
  }
  .live button[aria-current] {
    color: #d4d4d4;
    background: transparent;
    box-shadow: none;
    height: 44px;
    padding: 0;
    font-variant-numeric: tabular-nums;
  }
  .live strong {
    color: var(--scanner-accent);
  }
  .emergency,
  .emergency[aria-current] {
    background: #ff555529;
    color: #ffaaaa;
  }
</style>
