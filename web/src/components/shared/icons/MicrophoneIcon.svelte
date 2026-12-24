<script lang="ts">
  interface Props {
    class?: string;
  }

  let { class: className = 'w-3 h-3' }: Props = $props();
</script>

<svg class={className} viewBox="0 0 16 16" fill="currentColor">
  <path d="M8 1a2 2 0 0 0-2 2v4a2 2 0 1 0 4 0V3a2 2 0 0 0-2-2Z"/>
  <path d="M4.5 7a.5.5 0 0 0-1 0 4.5 4.5 0 0 0 4 4.473V13H6a.5.5 0 0 0 0 1h4a.5.5 0 0 0 0-1H8.5v-1.527A4.5 4.5 0 0 0 12.5 7a.5.5 0 0 0-1 0 3.5 3.5 0 1 1-7 0Z"/>
</svg>
