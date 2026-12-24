<script module lang="ts">
  export const colorClasses: Record<string, string> = {
    red: 'bg-red-500/20 text-red-400 border-red-500/30',
    purple: 'bg-purple-500/20 text-purple-400 border-purple-500/30',
    cyan: 'bg-cyan-500/20 text-cyan-400 border-cyan-500/30',
    teal: 'bg-teal-500/20 text-teal-400 border-teal-500/30',
    gray: 'bg-neutral-700/40 text-neutral-300 border-neutral-600/30',
    orange: 'bg-orange-500/20 text-orange-400 border-orange-500/30',
    'warm-gray': 'bg-stone-700/40 text-stone-300 border-stone-600/30',
    'cool-gray': 'bg-slate-700/40 text-slate-300 border-slate-600/30',
  };
</script>

<script lang="ts">
  interface Props {
    color?: 'red' | 'purple' | 'cyan' | 'teal' | 'gray' | 'orange' | 'warm-gray' | 'cool-gray';
    interactive?: boolean;
    highlighted?: boolean;
    onclick?: () => void;
    tooltip?: string;
    children?: import('svelte').Snippet;
  }

  let {
    color = 'gray',
    interactive = false,
    highlighted = false,
    onclick,
    tooltip,
    children,
  }: Props = $props();
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<span
  class="inline-flex items-center gap-1 px-2 py-0.5 text-xs font-medium rounded border whitespace-nowrap {colorClasses[color] || colorClasses.gray} {interactive ? 'cursor-pointer hover:brightness-125' : ''} {highlighted ? 'ring-1 ring-white/60 brightness-150' : ''}"
  onclick={interactive ? onclick : undefined}
  role={interactive ? 'button' : undefined}
  tabindex={interactive ? 0 : undefined}
  title={tooltip}
>
  {#if children}
    {@render children()}
  {/if}
</span>
