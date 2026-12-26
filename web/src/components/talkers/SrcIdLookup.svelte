<script lang="ts">
  import { primarySystem } from '../../lib/api/systems';
  import { onMount, untrack } from 'svelte';
  import AudioPlayerBar from '../shared/AudioPlayerBar.svelte';
  import Tag from '../shared/Tag.svelte';
  import MicrophoneIcon from '../shared/icons/MicrophoneIcon.svelte';
  import ClockIcon from '../shared/icons/ClockIcon.svelte';
  import { colorForTimestamp, formatTimeDiff, formatDateTime } from '../../lib/utils/format';
  import { useNow, ageSecs } from '../../lib/utils/channels.svelte';
  import { fetchRecordingsForSrcId, createAlias, fetchAliases, type SrcRecording, type TalkerAlias } from '../../lib/api/talkers';

  interface Props {
    apiKey: string;
    tgidNames?: Record<number, string>;
    initialSrcId?: string;
  }

  let { apiKey, tgidNames = {}, initialSrcId = '' }: Props = $props();

  let srcIdInput = $state(untrack(() => initialSrcId));
  let srcId = $state<number | null>(null);
  let recordings = $state<SrcRecording[]>([]);
  let loading = $state(false);
  let saving = $state(false);
  let saved = $state(false);
  let customAlias = $state('');
  let selectedDept = $state('');
  let existingAlias = $state<TalkerAlias | null>(null);
  let aliases = $state<TalkerAlias[]>([]);

  // Derive unique department names from tgidNames
  let departments = $derived(() => {
    const depts = new Set<string>();
    for (const name of Object.values(tgidNames)) {
      const dept = name.split(' - ')[0];
      if (dept) depts.add(dept);
    }
    return [...depts].sort();
  });

  const clock = useNow();

  async function loadAliases() {
    try {
      aliases = await fetchAliases();
    } catch (e) {
      console.error('Failed to load aliases', e);
    }
  }

  // Load aliases on first use
  loadAliases();

  onMount(() => {
    if (initialSrcId) lookup();
  });

  async function lookup() {
    const id = parseInt(srcIdInput);
    if (isNaN(id) || id <= 0) return;
    srcId = id;
    loading = true;
    saved = false;

    // Check for existing alias
    existingAlias = aliases.find((a) => a.src_id === id) || null;
    if (existingAlias) {
      customAlias = existingAlias.alias;
      selectedDept = existingAlias.department || '';
    } else {
      customAlias = '';
      selectedDept = '';
    }

    try {
      recordings = await fetchRecordingsForSrcId(apiKey, primarySystem, id);
    } catch (e) {
      console.error('Lookup failed', e);
      recordings = [];
    } finally {
      loading = false;
    }
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.key === 'Enter') lookup();
  }

  async function assignAlias(alias: string, role = '', department = '') {
    if (!srcId) return;
    saving = true;
    try {
      await createAlias(apiKey, srcId, alias, role, department);
      saved = true;
      loadAliases();
    } catch (e) {
      console.error('Failed to create alias', e);
    } finally {
      saving = false;
    }
  }

  async function assignCustom() {
    if (!customAlias.trim()) return;
    await assignAlias(customAlias.trim(), 'unit', selectedDept);
  }
</script>

<div class="space-y-6">
  <h1 class="text-xl font-bold">Speaker Lookup</h1>

  <!-- Search -->
  <div class="flex gap-2">
    <!-- svelte-ignore a11y_autofocus -->
    <input
      type="text"
      bind:value={srcIdInput}
      onkeydown={handleKeydown}
      placeholder="Enter src_id..."
      autofocus
      class="flex-1 px-4 py-2 bg-surface border border-border rounded-lg text-text-primary placeholder:text-text-muted focus:outline-none focus:border-accent-orange"
    />
    <button
      class="px-4 py-2 text-sm font-medium bg-accent-orange text-black rounded-lg hover:bg-orange-600 transition-colors disabled:opacity-50"
      onclick={lookup}
      disabled={loading}
    >
      {loading ? 'Loading...' : 'Lookup'}
    </button>
  </div>

  {#if srcId !== null}
    <!-- Quick assign buttons -->
    <div class="space-y-2">
      <div class="flex items-center gap-2">
        <h4 class="text-xs font-semibold text-text-muted uppercase tracking-wide">
          {existingAlias ? 'Update Alias' : 'Quick Assign'}
        </h4>
        {#if existingAlias}
          <Tag color="teal">{existingAlias.alias}</Tag>
        {/if}
      </div>
      {#if saved}
        <div class="text-sm text-accent-green">Alias saved.</div>
      {:else}
        <div class="space-y-2">
          <!-- Department selector -->
          <select
            bind:value={selectedDept}
            class="w-full px-3 py-1.5 text-sm bg-surface border border-border rounded-md text-text-primary focus:outline-none focus:border-accent-orange"
          >
            <option value="">No department</option>
            {#each departments() as dept}
              <option value={dept}>{dept}</option>
            {/each}
          </select>

          <!-- Quick buttons -->
          <div class="flex flex-wrap gap-2">
            <button
              class="px-3 py-1.5 text-sm font-medium bg-blue-600 text-white rounded-md hover:bg-blue-700 transition-colors disabled:opacity-50"
              onclick={() => assignAlias('Dispatch', 'dispatch', selectedDept)}
              disabled={saving}
            >
              Dispatch
            </button>
          </div>

          <!-- Custom alias -->
          <div class="flex gap-1">
            <input
              type="text"
              bind:value={customAlias}
              placeholder="Custom alias..."
              class="flex-1 px-3 py-1.5 text-sm bg-surface border border-border rounded-md text-text-primary placeholder:text-text-muted focus:outline-none focus:border-accent-orange"
            />
            <button
              class="px-3 py-1.5 text-sm font-medium bg-accent-green text-white rounded-md hover:bg-green-600 transition-colors disabled:opacity-50"
              onclick={assignCustom}
              disabled={saving || !customAlias.trim()}
            >
              Assign
            </button>
          </div>
        </div>
      {/if}
    </div>

    <!-- Recordings -->
    <div class="space-y-2">
      <h4 class="text-xs font-semibold text-text-muted uppercase tracking-wide">
        Recordings ({recordings.length})
      </h4>
      {#if loading}
        <div class="text-xs text-text-muted py-2">Loading recordings...</div>
      {:else if recordings.length === 0}
        <div class="text-xs text-text-muted py-2">No transcribed recordings found</div>
      {:else}
        {#each recordings as rec}
          {const diffSecs = $derived(ageSecs(clock.now, rec.timestamp))}
          <div class="bg-surface-elevated rounded-md p-3 border border-border space-y-1.5">
            <div class="flex flex-wrap items-center gap-1.5">
              <Tag color={colorForTimestamp(diffSecs) as any}>
                {formatTimeDiff(diffSecs)} ago
              </Tag>
              <Tag color="cool-gray">
                <ClockIcon />
                {formatDateTime(rec.timestamp)}
              </Tag>
              <Tag color="gray">
                {tgidNames[rec.tgid] || `TGID ${rec.tgid}`}
              </Tag>
            </div>
            {#if rec.transcription}
              <div class="text-sm text-text-secondary italic">"{rec.transcription}"</div>
            {/if}
            {#if rec.file_url}
              <AudioPlayerBar src={rec.file_url} />
            {/if}
          </div>
        {/each}
      {/if}
    </div>
  {/if}
</div>
