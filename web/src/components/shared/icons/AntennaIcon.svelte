<script lang="ts">
  interface Props {
    class?: string;
  }

  let { class: className = 'w-5 h-5' }: Props = $props();
</script>

<svg class={className} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
  <path d="M12 14v8" />
  <path d="M9 22h6" />
  <circle cx="12" cy="14" r="1.5" fill="currentColor" stroke="none" />
  <path d="M9 11a4.5 4.5 0 0 1 6 0" />
  <path d="M6.5 8a8 8 0 0 1 11 0" />
  <path d="M4 5a12 12 0 0 1 16 0" />
</svg>
