import type { Aircraft } from '../state/aircraft.svelte';

// Both silhouettes point north. Leaflet positions the marker and the map rotates the SVG.
const plane = `
  <path d="M16 2C17.6 2 18.4 4.6 18.4 7.5V11L29.5 18V21L18.4 17.8
    17.7 24.5 22 27.5V30L16 28.6 10 30V27.5L14.3 24.5 13.6 17.8
    2.5 21V18L13.6 11V7.5C13.6 4.6 14.4 2 16 2Z"/>`;

const rotor = 'M4 4L28 22M4 22L28 4';
const helicopter = `
  <path d="M16 2C11.5 2 10 5.6 10 10V14Q10 18 14.3 19L15 26H11V28H15V30H17V28H21V26H17
    L17.7 19Q22 18 22 14V10C22 5.6 20.5 2 16 2Z"/>
  <path fill="#08141d" stroke="none" d="M12 8Q12.6 4 16 4T20 8Q16 6 12 8Z"/>
  <g stroke-linecap="round">
    <path d="${rotor}" stroke-width="4"/>
    <path d="${rotor}" stroke="currentColor" stroke-width="2"/>
    <circle cx="16" cy="13" r="2" stroke-width="2"/>
  </g>`;

const colors = { fixed_wing: '#ffe09c', helicopter: '#b7e6ff', medevac: '#ff988d' };

export function aircraftSvg({ type, track }: Aircraft): string {
  return `<svg class="aircraft-marker" width="32" height="32" viewBox="0 0 32 32"
    style="transform: rotate(${Number(track)}deg)" aria-hidden="true"
    color="${colors[type]}" fill="currentColor" stroke="#08141d" stroke-width="3.5"
    stroke-linejoin="round" paint-order="stroke">
    ${type === 'fixed_wing' ? plane : helicopter}
  </svg>`;
}
