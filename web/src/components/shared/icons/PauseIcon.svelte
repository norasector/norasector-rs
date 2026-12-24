<script lang="ts">
  interface Props {
    class?: string;
  }

  let { class: className = 'w-4 h-4' }: Props = $props();
</script>

<svg class={className} viewBox="0 0 24 24" fill="currentColor">
  <rect x="6" y="4" width="4" height="16" rx="1"/>
  <rect x="14" y="4" width="4" height="16" rx="1"/>
</svg>
