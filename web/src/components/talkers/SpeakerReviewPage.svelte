<script lang="ts">
  import { onMount } from 'svelte';
  import ProposalCard from './ProposalCard.svelte';
  import SrcIdLookup from './SrcIdLookup.svelte';
  import Logo from '../shared/Logo.svelte';
  import { fetchProposals, reviewProposal } from '../../lib/api/talkers';
  import { fetchSystems, ALL_SYSTEM_IDS } from '../../lib/api/systems';
  import type { TalkerProposal } from '../../lib/api/talkers';
  import type { System } from '../../lib/api/types';

  const STORAGE_KEY = 'norasector:review-key';

  let apiKey = $state(localStorage.getItem(STORAGE_KEY) || '');
  let authenticated = $state(false);
  let authError = $state('');
  let proposals = $state<TalkerProposal[]>([]);
  let currentIndex = $state(0);
  let loading = $state(false);
  let statusFilter = $state('pending');
  let tgidNames = $state<Record<number, string>>({});
  let tab = $state<'proposals' | 'lookup'>('proposals');
  let quickSrcId = $state('');

  // Auto-authenticate if we have a saved key
  onMount(() => {
    if (apiKey) authenticate();
  });

  async function authenticate() {
    authError = '';
    loading = true;
    try {
      await fetchProposals(apiKey, 'pending', 1, 1);
      localStorage.setItem(STORAGE_KEY, apiKey);
      authenticated = true;
      await loadData();
    } catch (e: any) {
      localStorage.removeItem(STORAGE_KEY);
      if (e.message?.includes('403')) {
        authError = 'Invalid password';
      } else {
        authError = e.message || 'Connection error';
      }
    } finally {
      loading = false;
    }
  }

  async function loadData() {
    loading = true;
    try {
      const [proposalResult, systems] = await Promise.all([
        fetchProposals(apiKey, statusFilter, 1, 50),
        fetchSystems(ALL_SYSTEM_IDS),
      ]);
      proposals = proposalResult;
      buildTgidNames(systems);
    } catch (e) {
      console.error('Failed to load data', e);
    } finally {
      loading = false;
    }
  }

  function buildTgidNames(systems: System[]) {
    const names: Record<number, string> = {};
    for (const sys of systems) {
      for (const [deptName, dept] of Object.entries(sys.departments)) {
        for (const chan of dept.channels) {
          names[chan.tgid] = `${deptName} - ${chan.name}`;
        }
      }
    }
    tgidNames = names;
  }

  async function handleReview(id: number, action: 'approve' | 'reject', notes: string, aliasOverride: string) {
    try {
      await reviewProposal(apiKey, id, action, notes, aliasOverride);
      const remaining = proposals.filter((p) => p.id !== id);
      // Clamp index before updating proposals so the {#key} block
      // sees the correct next proposal when it remounts
      if (currentIndex >= remaining.length && remaining.length > 0) {
        currentIndex = remaining.length - 1;
      }
      proposals = remaining;
    } catch (e) {
      console.error('Review failed', e);
    }
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.key === 'Enter') authenticate();
  }
</script>

<div class="min-h-screen bg-[#0a0a0a] text-text-primary overflow-y-auto" style="height: 100vh;">
  <!-- Header -->
  <div class="border-b border-border px-4 py-3 flex items-center gap-3">
    <a href="/" class="flex items-center gap-2 hover:opacity-80 transition-opacity">
      <Logo size="1.5rem" />
      <span class="text-sm font-semibold">NoraSector</span>
    </a>
    <span class="text-text-muted">/</span>
    <span class="text-sm text-text-secondary">Speaker Review</span>
  </div>

  <div class="max-w-3xl mx-auto px-4 py-8">
    {#if !authenticated}
      <!-- Login -->
      <div class="flex flex-col items-center gap-6 mt-16">
        <Logo size="3rem" />
        <h1 class="text-xl font-bold">Speaker Identification Review</h1>
        <p class="text-sm text-text-secondary text-center max-w-sm">
          Review AI-generated speaker identification proposals. Enter the admin password to continue.
        </p>
        <div class="w-full max-w-xs space-y-3">
          <!-- svelte-ignore a11y_autofocus -->
          <input
            type="password"
            bind:value={apiKey}
            onkeydown={handleKeydown}
            placeholder="Admin password"
            autofocus
            class="w-full px-4 py-2 bg-surface border border-border rounded-lg text-text-primary placeholder:text-text-muted focus:outline-none focus:border-accent-orange"
          />
          {#if authError}
            <p class="text-sm text-red-400">{authError}</p>
          {/if}
          <button
            class="w-full px-4 py-2 text-sm font-medium bg-accent-orange text-black rounded-lg hover:bg-orange-600 transition-colors disabled:opacity-50"
            onclick={authenticate}
            disabled={loading}
          >
            {loading ? 'Connecting...' : 'Sign In'}
          </button>
        </div>
      </div>
    {:else}
      <!-- Tab switcher -->
      <div class="flex gap-1 mb-6">
        <button
          class="px-4 py-1.5 text-sm rounded-md transition-colors {tab === 'proposals'
            ? 'bg-accent-orange text-black font-medium'
            : 'bg-surface border border-border text-text-secondary hover:text-text-primary'}"
          onclick={() => { tab = 'proposals'; }}
        >
          Proposals
        </button>
        <button
          class="px-4 py-1.5 text-sm rounded-md transition-colors {tab === 'lookup'
            ? 'bg-accent-orange text-black font-medium'
            : 'bg-surface border border-border text-text-secondary hover:text-text-primary'}"
          onclick={() => { tab = 'lookup'; }}
        >
          Lookup
        </button>
      </div>

      <!-- Quick src_id jump -->
      <div class="flex gap-2 mb-6">
        <input
          type="text"
          bind:value={quickSrcId}
          onkeydown={(e) => { if (e.key === 'Enter') { tab = 'lookup'; } }}
          placeholder="Paste src_id to review..."
          class="flex-1 px-4 py-2 bg-surface border border-border rounded-lg text-text-primary placeholder:text-text-muted focus:outline-none focus:border-accent-orange font-mono"
        />
        <button
          class="px-4 py-2 text-sm font-medium bg-accent-orange text-black rounded-lg hover:bg-orange-600 transition-colors disabled:opacity-50"
          onclick={() => { tab = 'lookup'; }}
          disabled={!quickSrcId.trim()}
        >
          Load
        </button>
      </div>

      {#if tab === 'proposals'}
        <!-- Review interface -->
        <div class="space-y-6">
          <div class="flex items-center justify-between">
            <h1 class="text-xl font-bold">Speaker Proposals</h1>
            <div class="flex gap-1">
              {#each ['pending', 'approved', 'rejected'] as s}
                <button
                  class="px-3 py-1 text-xs rounded-md transition-colors {statusFilter === s
                    ? 'bg-accent-orange text-black font-medium'
                    : 'bg-surface border border-border text-text-secondary hover:text-text-primary'}"
                  onclick={() => { statusFilter = s; currentIndex = 0; loadData(); }}
                >
                  {s}
                </button>
              {/each}
            </div>
          </div>

          {#if loading}
            <div class="text-center text-text-muted py-12">Loading proposals...</div>
          {:else if proposals.length === 0}
            <div class="text-center text-text-muted py-12">
              No {statusFilter} proposals.
            </div>
          {:else if statusFilter === 'pending'}
            <!-- One at a time for pending -->
            {const current = $derived(proposals[currentIndex])}
            {#if current}
              <div class="text-xs text-text-muted mb-2 text-right">
                {currentIndex + 1} of {proposals.length}
              </div>
              {#key current.id}
                <ProposalCard proposal={current} {apiKey} {tgidNames} onreview={handleReview} />
              {/key}
            {/if}
          {:else}
            <!-- List view for approved/rejected -->
            <div class="space-y-4">
              {#each proposals as proposal (proposal.id)}
                <ProposalCard {proposal} {apiKey} {tgidNames} onreview={handleReview} />
              {/each}
            </div>
          {/if}
        </div>
      {:else}
        {#key quickSrcId}
          <SrcIdLookup {apiKey} {tgidNames} initialSrcId={quickSrcId} />
        {/key}
      {/if}
    {/if}
  </div>
</div>
