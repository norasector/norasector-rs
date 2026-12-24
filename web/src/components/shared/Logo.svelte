<script lang="ts">
  interface Props {
    size?: string;
  }

  let { size = '1.75rem' }: Props = $props();
</script>

<svg class="shrink-0" style:width={size} style:height={size} viewBox="0 0 512 512">
  <path d="M -20,256 C 40,570 176,570 256,256 S 472,-58 536,256"
        fill="none" stroke="#888888" stroke-width="9" stroke-linecap="round"
        transform="rotate(12, 256, 256)"/>
  <text x="128" y="240" font-family="Arial Black, Impact, Arial, sans-serif"
        font-weight="900" font-size="210" fill="#cc0000" text-anchor="middle"
        font-style="italic">N</text>
  <text x="358" y="420" font-family="Arial Black, Impact, Arial, sans-serif"
        font-weight="900" font-size="210" fill="#cc0000" text-anchor="middle"
        font-style="italic">S</text>
</svg>
