<script lang="ts">
  import { region } from '../../lib/api/systems';
  import { loadInitialChannels } from '../../lib/state/channels.svelte';
  import { channelPresets, generateChannelLink } from '../../lib/utils/channels';
  import StarterPacks from './StarterPacks.svelte';
  import BrandMark from '../shared/BrandMark.svelte';
  import SiteFeature from '../shared/SiteFeature.svelte';

  let { onconnect }: { onconnect: (autoConnect: boolean, tgids: Record<number, number[]>) => void } =
    $props();
  const initial = loadInitialChannels();
  const saved = channelPresets.find(
    (p) => generateChannelLink(p.tgids) === generateChannelLink(initial.tgids),
  );
  let selected = $state(saved ?? channelPresets[0]);
  let choosing = $state(initial.usedDefaults);
  let autoConnect = $state(false);
</script>

<main>
  <div class="launch">
    <div class="brand"><BrandMark size={32} /> NoraSector</div>
    <h1>{choosing ? 'Choose a starter pack' : 'Welcome back'}</h1>
    <p>Listen to live dispatch and replay recent calls across {region.name}.</p>
    {#if choosing}
      <StarterPacks bind:selected />
    {:else}
      <div class="saved">
        <strong>
          {saved?.label ?? 'My channels'} · {Object.values(initial.tgids).flat().length} channels
        </strong>
        <button onclick={() => (choosing = true)}>Change</button>
      </div>
    {/if}
    <button class="action" onclick={() => onconnect(autoConnect, choosing ? selected.tgids : initial.tgids)}>
      Start listening
    </button>
    <label><input type="checkbox" bind:checked={autoConnect} /> Connect automatically when I return</label>
    <SiteFeature placement="launch" />
  </div>
</main>

<style>
  main {
    height: 100%;
    overflow: auto;
    display: flex;
    padding: 24px 18px;
  }
  .launch {
    margin: auto;
    width: min(100%, 420px);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 22px;
    font-weight: 750;
    letter-spacing: -0.8px;
  }
  h1 {
    font-size: 28px;
    font-weight: 750;
    letter-spacing: -1px;
    margin: 26px 0 4px;
  }
  p {
    color: #bdbdbd;
    margin-bottom: 20px;
  }
  .saved {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  .saved button {
    color: var(--scanner-accent);
    min-height: 44px;
    cursor: pointer;
  }
  .action {
    margin: 24px 0 6px;
    width: 100%;
    min-height: 50px;
  }
  label {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 9px;
    min-height: 44px;
    color: #ccc;
    font-size: 14px;
    cursor: pointer;
  }
  input {
    accent-color: var(--color-accent-orange);
    width: 18px;
    height: 18px;
    flex: none;
  }
  @media (max-height: 740px) {
    main { padding-block: 12px; }
    h1 { margin-top: 12px; }
    p { margin-bottom: 12px; }
    .action { margin: 14px 0 2px; }
  }
</style>
