<script lang="ts">
  import { patchPeers } from '../../lib/state/patches.svelte';
  import LinkIcon from '../shared/icons/LinkIcon.svelte';
  import { channelName, type Channel } from './model';

  let { channel }: { channel: Channel } = $props();
  const peers = $derived(patchPeers(channel));
</script>

{#if peers.length}
  <span class="patch" title="These channels share live audio until the patch ends. Your tuning stays the same.">
    <LinkIcon class="size-[15px] shrink-0 mt-px" />
    <span><strong>Patched with</strong> {peers.map(channelName).join(' · ')}</span>
  </span>
{/if}

<style>
  .patch {
    display: flex;
    gap: 5px;
    color: #99dfd7;
    font-size: 13px;
    font-weight: 450;
    line-height: 18px;
    text-align: left;
    overflow-wrap: anywhere;
  }
  strong { font-weight: 650; }
</style>
