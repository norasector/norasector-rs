<script lang="ts">
  import Modal from '../shared/Modal.svelte';
  import StarterPacks from './StarterPacks.svelte';
  import { channelPresets, generateChannelLink } from '../../lib/utils/channels';
  import { getActivityState } from '../../lib/state/activity.svelte';

  let {
    open = $bindable(false),
    onselect,
  }: {
    open: boolean;
    onselect: (tgids: Record<number, number[]>) => void;
  } = $props();

  let selected = $state(channelPresets[0]);
  $effect(() => {
    if (open) {
      const current = generateChannelLink(getActivityState().tunedTgids);
      selected = channelPresets.find((p) => generateChannelLink(p.tgids) === current) ?? channelPresets[0];
    }
  });
</script>

<Modal bind:open title="Starter packs" maxWidth="max-w-md">
  <StarterPacks bind:selected />
  <p class="mt-4 text-sm text-neutral-300">Applying a pack replaces your current channels.</p>
  <div class="flex gap-3 mt-5">
    <button class="action secondary" onclick={() => (open = false)}>Cancel</button>
    <button
      class="action flex-1"
      onclick={() => {
        open = false;
        onselect(selected.tgids);
      }}
    >
      Apply pack
    </button>
  </div>
</Modal>
