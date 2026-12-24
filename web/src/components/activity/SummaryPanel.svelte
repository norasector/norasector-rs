<script lang="ts">
  import { region } from '../../lib/api/systems';
  import { onDestroy } from 'svelte';
  import DOMPurify from 'dompurify';
  import { marked } from 'marked';
  import { getSummaryState } from '../../lib/state/summary.svelte';

  const summaryState = getSummaryState();
  const groupLabels = region.summary_labels ?? {};

  let now = $state(Date.now());
  const timer = setInterval(() => { now = Date.now(); }, 15000);
  onDestroy(() => clearInterval(timer));

  function timeAgo(isoStr: string, _now: number): string {
    const diff = _now - new Date(isoStr).getTime();
    const mins = Math.floor(diff / 60000);
    if (mins < 1) return 'just now';
    if (mins < 60) return `${mins}m ago`;
    const hrs = Math.floor(mins / 60);
    return `${hrs}h ago`;
  }

  marked.setOptions({ breaks: true, gfm: true });

  let all = $derived(
    summaryState.summaries.map((s) => ({
      ...s,
      hasIncidents: s.summary && s.summary !== 'No significant incidents.',
      html: s.summary ? DOMPurify.sanitize(marked.parse(s.summary, {async: false}), {
        ALLOWED_TAGS: ['h1', 'h2', 'h3', 'p', 'em', 'strong', 'ol', 'ul', 'li', 'br', 'blockquote', 'hr'],
        ALLOWED_ATTR: [],
      }) : '',
    }))
  );
</script>

<div class="space-y-3" data-tour="summary-panel">
  <h1>Radio summaries</h1>
  <p class="text-sm text-text-muted">Summaries are AI-generated from recording transcripts and may be inaccurate.</p>
  {#each all as summary (summary.group_name)}
    <div class="rounded-2xl bg-surface-raised p-4">
      <div class="flex items-center justify-between mb-2">
        <span class="text-base font-bold text-text-primary">
          {groupLabels[summary.group_name] ?? summary.group_name}
        </span>
        <span class="text-xs text-text-muted">
          {timeAgo(summary.created_at, now)}
        </span>
      </div>
      {#if summary.hasIncidents}
        <div class="summary-content">
          {@html summary.html}
        </div>
      {:else}
        <p class="text-xs text-text-muted italic">No significant incidents.</p>
      {/if}
    </div>
  {/each}
  {#if all.length === 0}
    <p class="text-xs text-text-muted text-center py-4">No summaries yet.</p>
  {/if}
</div>

<style>
  .summary-content {
    font-size: 0.9rem;
    line-height: 1.6;
    color: #d4d4d4;
  }
  .summary-content :global(h2) {
    font-size: 1rem;
    font-weight: 700;
    color: var(--color-text-primary);
    margin: 0.5rem 0 0.2rem;
  }
  .summary-content :global(h3) {
    font-size: 0.95rem;
    font-weight: 700;
    color: var(--color-text-primary);
    margin: 0.5rem 0 0.2rem;
  }
  .summary-content :global(h4) {
    font-size: 0.9rem;
    font-weight: 600;
    color: var(--color-text-primary);
    margin: 0.4rem 0 0.15rem;
  }
  .summary-content :global(strong) {
    color: var(--color-text-primary);
    font-weight: 600;
  }
  .summary-content :global(em) {
    font-style: italic;
  }
  .summary-content :global(strong em),
  .summary-content :global(em strong) {
    font-weight: 700;
    font-size: 0.95rem;
  }
  .summary-content :global(ol),
  .summary-content :global(ul) {
    list-style-position: inside;
    padding-left: 0;
    margin: 0.25rem 0;
  }
  .summary-content :global(ol) {
    list-style-type: decimal;
  }
  .summary-content :global(li) {
    margin-bottom: 0.375rem;
  }
  .summary-content :global(p) {
    margin: 0.25rem 0;
  }
</style>
