<script lang="ts">
  interface Props {
    direction?: 'left' | 'right' | 'down' | 'up';
    class?: string;
  }

  let { direction = 'right', class: className = 'w-4 h-4' }: Props = $props();

  const paths: Record<string, string> = {
    left: 'M15 19l-7-7 7-7',
    right: 'M9 5l7 7-7 7',
    down: 'M19 9l-7 7-7-7',
    up: 'M5 15l7-7 7 7',
  };
</script>

<svg class={className} fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2">
  <path stroke-linecap="round" stroke-linejoin="round" d={paths[direction]} />
</svg>
