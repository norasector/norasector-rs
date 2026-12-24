<script lang="ts">
  interface Props {
    class?: string;
  }

  let { class: className = 'w-3 h-3' }: Props = $props();
</script>

<svg class={className} viewBox="0 0 16 16" fill="currentColor">
  <path d="M2 3a1 1 0 011-1h10a1 1 0 011 1v10a1 1 0 01-1 1H3a1 1 0 01-1-1V3zm3 2v6l5-3-5-3z"/>
</svg>
