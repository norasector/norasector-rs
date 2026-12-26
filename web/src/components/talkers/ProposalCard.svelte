<script lang="ts">
  import { onMount } from 'svelte';
  import AudioPlayerBar from '../shared/AudioPlayerBar.svelte';
  import Tag from '../shared/Tag.svelte';
  import MicrophoneIcon from '../shared/icons/MicrophoneIcon.svelte';
  import ClockIcon from '../shared/icons/ClockIcon.svelte';
  import { colorForTimestamp, formatTimeDiff, formatDateTime } from '../../lib/utils/format';
  import { useNow, ageSecs } from '../../lib/utils/channels.svelte';
  import type { TalkerProposal } from '../../lib/api/talkers';
  import { fetchRecordingsForSrcId, type SrcRecording } from '../../lib/api/talkers';

  interface Props {
    proposal: TalkerProposal;
    apiKey: string;
    tgidNames?: Record<number, string>;
    onreview: (id: number, action: 'approve' | 'reject', notes: string, aliasOverride: string) => void | Promise<void>;
  }

  let { proposal, apiKey, tgidNames = {}, onreview }: Props = $props();

  let notes = $state('');
  let aliasOverride = $state('');
  let showOverride = $state(false);
  let submitting = $state(false);
  let recordings = $state<SrcRecording[]>([]);
  let loadingRecordings = $state(true);

  const clock = useNow();

  onMount(async () => {
    try {
      recordings = await fetchRecordingsForSrcId(apiKey, proposal.system_id, proposal.src_id);
    } catch (e) {
      console.error('Failed to load recordings for src_id', proposal.src_id, e);
    } finally {
      loadingRecordings = false;
    }
  });

  function confidenceColor(c: number): 'teal' | 'orange' | 'red' {
    if (c >= 0.8) return 'teal';
    if (c >= 0.6) return 'orange';
    return 'red';
  }

  async function handleAction(action: 'approve' | 'reject') {
    submitting = true;
    try {
      await onreview(proposal.id, action, notes, showOverride ? aliasOverride : '');
    } finally {
      submitting = false;
    }
  }
</script>

<div class="bg-surface-elevated border border-border rounded-lg p-4 space-y-3">
  <!-- Header -->
  <div class="flex items-start justify-between gap-3">
    <div class="flex items-center gap-2 min-w-0">
      <Tag color="teal">
        <MicrophoneIcon />
        {proposal.src_id}
      </Tag>
      <span class="text-lg font-semibold text-text-primary truncate">{proposal.proposed_alias}</span>
    </div>
    <Tag color={confidenceColor(proposal.confidence)}>
      {(proposal.confidence * 100).toFixed(0)}%
    </Tag>
  </div>

  <!-- Meta -->
  <div class="flex flex-wrap gap-2 text-xs">
    {#if proposal.proposed_role}
      <Tag color="purple">{proposal.proposed_role}</Tag>
    {/if}
    {#if proposal.proposed_department}
      <Tag color="cyan">{proposal.proposed_department}</Tag>
    {/if}
  </div>

  <!-- Reasoning -->
  <div class="text-sm text-text-secondary bg-surface rounded-md p-3 border border-border">
    {proposal.reasoning}
  </div>

  <!-- Top actions -->
  <div class="flex items-center gap-2">
    <button
      class="px-4 py-1.5 text-sm font-medium bg-accent-green text-white rounded-md hover:bg-green-600 transition-colors disabled:opacity-50"
      onclick={() => handleAction('approve')}
      disabled={submitting}
    >
      Approve
    </button>
    <button
      class="px-4 py-1.5 text-sm font-medium border border-border text-text-secondary rounded-md hover:text-text-primary hover:bg-surface-hover transition-colors disabled:opacity-50"
      onclick={() => handleAction('reject')}
      disabled={submitting}
    >
      Skip
    </button>
    <button
      class="px-3 py-1.5 text-xs text-text-muted hover:text-text-secondary transition-colors"
      onclick={() => { showOverride = !showOverride; }}
    >
      {showOverride ? 'Hide' : 'Edit'} alias
    </button>
  </div>

  <!-- Alias override (inline, right after actions) -->
  {#if showOverride}
    <div>
      <label for={'alias-' + proposal.id} class="block text-xs text-text-muted mb-1">Override alias</label>
      <input id={'alias-' + proposal.id}
        type="text"
        bind:value={aliasOverride}
        placeholder={proposal.proposed_alias}
        class="w-full px-3 py-1.5 text-sm bg-surface border border-border rounded-md text-text-primary placeholder:text-text-muted focus:outline-none focus:border-accent-orange"
      />
    </div>
  {/if}

  <!-- Recordings from API -->
  <div class="space-y-2">
    <h4 class="text-xs font-semibold text-text-muted uppercase tracking-wide">
      Recordings ({recordings.length})
    </h4>
    {#if loadingRecordings}
      <div class="text-xs text-text-muted py-2">Loading recordings...</div>
    {:else if recordings.length === 0}
      <div class="text-xs text-text-muted py-2">No recordings found</div>
    {:else}
      {#each recordings as rec}
        {const diffSecs = $derived(ageSecs(clock.now, rec.timestamp))}
        <div class="bg-surface rounded-md p-3 border border-border space-y-1.5">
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

  <!-- Notes -->
  <div>
    <label for={'notes-' + proposal.id} class="block text-xs text-text-muted mb-1">Notes (optional)</label>
    <input id={'notes-' + proposal.id}
      type="text"
      bind:value={notes}
      placeholder="Add reviewer notes..."
      class="w-full px-3 py-1.5 text-sm bg-surface border border-border rounded-md text-text-primary placeholder:text-text-muted focus:outline-none focus:border-accent-orange"
    />
  </div>
</div>
