<script lang="ts">
  import { fly } from 'svelte/transition';
  import { onMount } from 'svelte';
  import CloseIcon from './icons/CloseIcon.svelte';

  interface Props {
    kind?: 'error' | 'warning' | 'info';
    title: string;
    subtitle?: string;
    caption?: string;
    timeout?: number;
    ondismiss?: () => void;
  }

  let {
    kind = 'info',
    title,
    subtitle = '',
    caption = '',
    timeout = 10000,
    ondismiss,
  }: Props = $props();

  const kindStyles: Record<string, string> = {
    error: 'border-l-red-500 bg-red-500/10',
    warning: 'border-l-orange-500 bg-orange-500/10',
    info: 'border-l-blue-500 bg-blue-500/10',
  };

  onMount(() => {
    if (timeout > 0) {
      const timer = setTimeout(() => ondismiss?.(), timeout);
      return () => clearTimeout(timer);
    }
  });
</script>

<div
  class="border border-border border-l-4 rounded-md p-3 mb-2 shadow-lg backdrop-blur-sm min-w-[280px] max-w-[360px] {kindStyles[kind]}"
  transition:fly={{ x: -100, duration: 300 }}
>
  <div class="flex justify-between items-start">
    <div>
      <div class="text-sm font-semibold text-text-primary">{title}</div>
      {#if subtitle}
        <div class="text-xs text-text-secondary mt-0.5">{subtitle}</div>
      {/if}
      {#if caption}
        <div class="text-xs text-text-muted mt-1">{caption}</div>
      {/if}
    </div>
    <button
      class="text-text-muted hover:text-text-primary ml-3 shrink-0"
      onclick={() => ondismiss?.()}
      aria-label="Dismiss"
    >
      <CloseIcon class="w-4 h-4" />
    </button>
  </div>
</div>
