<script lang="ts">
  import { feature } from '../../lib/site';

  let { placement }: { placement: 'launch' | 'menu' } = $props();
</script>

{#if feature}
  <a class={placement} href={feature.url} target="_blank" rel="noopener noreferrer">
    {feature.title}
    <svg aria-hidden="true" viewBox="0 0 20 20">
      <path d="M5 15 15 5M5.5 5H15v9.5" />
    </svg>
    <span class="sr-only"> (opens in a new tab)</span>
  </a>
{/if}

<style>
  a {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 44px;
    padding-block: 10px;
    color: var(--scanner-accent);
    font-size: 15px;
    font-weight: 600;
    letter-spacing: -0.2px;
    overflow-wrap: anywhere;
  }
  .launch {
    justify-content: center;
    margin-top: clamp(4px, 12vh - 80px, 18px);
    border-top: 1px solid var(--color-border);
    padding-top: 14px;
  }
  .menu {
    border-bottom: 1px solid var(--color-border);
  }
  svg {
    width: 17px;
    flex: none;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  a:hover { text-decoration: underline; text-underline-offset: 3px; }
  a:focus-visible { outline: 2px solid currentColor; outline-offset: 2px; }
</style>
