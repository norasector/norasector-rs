<script lang="ts">
  import { channelPresets, type ChannelPreset } from '../../lib/utils/channels';
  let { selected = $bindable() }: { selected: ChannelPreset } = $props();
</script>

<div class="packs" role="group" aria-label="Starter packs">
  {#each channelPresets as pack (pack.name)}
    {const chosen = $derived(selected.name === pack.name)}
    {const count = $derived(Object.values(pack.tgids).flat().length)}
    <button aria-pressed={chosen} onclick={() => (selected = pack)}>
      <span class="indicator"></span>
      <span class="copy">
        <strong>{pack.label}</strong>
        <span>{pack.description}</span>
      </span>
      <span class="total">{count} ch</span>
    </button>
  {/each}
</div>
{#if selected.note}<p>{selected.note}</p>{/if}

<style>
  .packs {
    display: grid;
    gap: 9px;
  }
  button {
    display: flex;
    align-items: center;
    gap: 12px;
    text-align: left;
    border-radius: 16px;
    border: 1px solid var(--color-border-light);
    padding: 14px;
    background: var(--color-surface-raised);
    cursor: pointer;
  }
  .indicator {
    flex: none;
    width: 17px;
    height: 17px;
    border-radius: 50%;
    border: 2px solid #737373;
  }
  .copy {
    display: grid;
    gap: 2px;
    color: #bdbdbd;
    font-size: 13px;
  }
  strong {
    color: #fafafa;
    font-size: 17px;
    letter-spacing: -0.35px;
  }
  .total {
    margin-left: auto;
    white-space: nowrap;
    color: #bdbdbd;
    font-size: 13px;
  }
  [aria-pressed='true'] {
    background: #f9731614;
    border-color: var(--color-accent-orange);
  }
  [aria-pressed='true'] .indicator {
    border: 5px solid var(--color-accent-orange);
  }
  [aria-pressed='true'] .total {
    color: var(--scanner-accent);
  }
  p {
    font-size: 13px;
    line-height: 1.45;
    color: #adadad;
    margin-top: 14px;
  }
  @media (max-height: 740px) {
    button { padding-block: 10px; }
    p { margin-top: 10px; }
  }
</style>
