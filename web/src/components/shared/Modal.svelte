<script lang="ts">
  import CloseIcon from './icons/CloseIcon.svelte';

  interface Props {
    open: boolean;
    title?: string;
    maxWidth?: string;
    minHeight?: string;
    primaryButtonText?: string;
    secondaryButtonText?: string;
    onprimary?: () => void;
    onsecondary?: () => void;
    onclose?: () => void;
    children?: import('svelte').Snippet;
  }

  let {
    open = $bindable(false),
    title = '',
    maxWidth = 'max-w-2xl',
    minHeight = '',
    primaryButtonText = '',
    secondaryButtonText = '',
    onprimary,
    onsecondary,
    onclose,
    children,
  }: Props = $props();

  function handleClose() {
    open = false;
    onclose?.();
  }

  function handleBackdropClick(e: MouseEvent) {
    if (e.target === e.currentTarget) {
      handleClose();
    }
  }

  $effect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') handleClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });
</script>

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events (Escape and Close button provide keyboard dismissal) -->
  <div
    role="presentation"
    class="fixed inset-0 z-[9000] flex items-center justify-center bg-black/60 backdrop-blur-sm"
    onclick={handleBackdropClick}
  >
    <div
      role="dialog"
      aria-modal="true"
      aria-label={title}
      class="dialog bg-surface border border-border rounded-[20px] shadow-2xl {maxWidth} {minHeight} w-full mx-4 max-h-[85vh] sm:max-h-[92vh] flex flex-col"
    >
      {#if title}
        <div class="flex items-center justify-between px-4 sm:px-6 py-3 border-b border-border">
          <h3 class="text-xl tracking-tight font-bold text-text-primary">{title}</h3>
          <button
            class="size-11 -mr-2 grid place-items-center rounded-full cursor-pointer text-neutral-300 hover:bg-surface-elevated"
            onclick={handleClose}
            aria-label="Close"
          >
            <CloseIcon />
          </button>
        </div>
      {/if}
      <div class="px-4 sm:px-6 py-4 overflow-y-auto flex-1">
        {#if children}
          {@render children()}
        {/if}
      </div>
      {#if primaryButtonText || secondaryButtonText}
        <div class="flex justify-end gap-3 px-4 sm:px-6 py-4 border-t border-border">
          {#if secondaryButtonText}
            <button class="action secondary" onclick={() => onsecondary?.()}>
              {secondaryButtonText}
            </button>
          {/if}
          {#if primaryButtonText}
            <button
              class="action"
              onclick={() => {
                onprimary?.();
              }}
            >
              {primaryButtonText}
            </button>
          {/if}
        </div>
      {/if}
    </div>
  </div>
{/if}

<style>
  .dialog {
    --color-text-muted: #aaa;
    --color-text-secondary: #c5c5c5;
  }
</style>
