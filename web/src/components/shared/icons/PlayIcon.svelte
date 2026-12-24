<script lang="ts">
  interface Props {
    class?: string;
  }

  let { class: className = 'w-4 h-4' }: Props = $props();
</script>

<svg class={className} viewBox="0 0 24 24" fill="currentColor">
  <path d="M8 5v14l11-7z"/>
</svg>
