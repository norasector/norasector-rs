<script lang="ts">
  import ChevronIcon from '../shared/icons/ChevronIcon.svelte';
  let { onclick }: { onclick: () => void } = $props();
</script>

<button {onclick}>
  <ChevronIcon direction="left" class="size-5" />
  Back
</button>

<style>
  button {
    display: inline-flex;
    align-items: center;
    min-height: 44px;
    padding-right: 10px;
    margin-left: -5px;
    color: var(--scanner-accent);
    font-size: 15px;
    font-weight: 600;
  }
</style>
