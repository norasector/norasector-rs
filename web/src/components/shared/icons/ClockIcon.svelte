<script lang="ts">
  interface Props {
    class?: string;
  }

  let { class: className = 'w-3 h-3' }: Props = $props();
</script>

<svg class={className} viewBox="0 0 16 16" fill="currentColor">
  <path d="M8 1a7 7 0 100 14A7 7 0 008 1zm0 12.5a5.5 5.5 0 110-11 5.5 5.5 0 010 11zM8.5 4H7v5l4.25 2.15.75-1.23-3.5-2.08V4z"/>
</svg>
