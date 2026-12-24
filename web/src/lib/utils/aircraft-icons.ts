// Single source of truth for aircraft SVG markup.
// Used by both Svelte icon components and Leaflet divIcon (which needs raw HTML strings).

export function helicopterSvg(color: string, size: number): string {
  return `<svg width="${size}" height="${size}" viewBox="0 0 48 48" fill="none" xmlns="http://www.w3.org/2000/svg"><g filter="url(#hs)"><path d="M24 8 C21 8 19 12 19 16 L19 30 C19 33 20 36 24 36 C28 36 29 33 29 30 L29 16 C29 12 27 8 24 8 Z" fill="${color}" stroke="white" stroke-width="1.5"/><ellipse cx="24" cy="13" rx="3" ry="3.5" fill="black" opacity="0.3" stroke="white" stroke-width="0.5"/><ellipse cx="24" cy="22" rx="18" ry="2.5" fill="${color}" fill-opacity="0.5" stroke="white" stroke-width="1"/><circle cx="24" cy="22" r="2" fill="${color}" stroke="white" stroke-width="1"/><rect x="22.5" y="35" width="3" height="8" rx="1" fill="${color}" stroke="white" stroke-width="1"/><ellipse cx="24" cy="43" rx="6" ry="1.5" fill="${color}" fill-opacity="0.5" stroke="white" stroke-width="0.8"/><line x1="16" y1="18" x2="16" y2="32" stroke="white" stroke-width="1.5" stroke-linecap="round"/><line x1="32" y1="18" x2="32" y2="32" stroke="white" stroke-width="1.5" stroke-linecap="round"/></g><defs><filter id="hs"><feDropShadow dx="0" dy="1" stdDeviation="2" flood-opacity="0.6"/></filter></defs></svg>`;
}

export function medevacSvg(color: string, size: number): string {
  return `<svg width="${size}" height="${size}" viewBox="0 0 48 48" fill="none" xmlns="http://www.w3.org/2000/svg"><g filter="url(#ms)"><path d="M24 8 C21 8 19 12 19 16 L19 30 C19 33 20 36 24 36 C28 36 29 33 29 30 L29 16 C29 12 27 8 24 8 Z" fill="${color}" stroke="white" stroke-width="1.5"/><ellipse cx="24" cy="13" rx="3" ry="3.5" fill="black" opacity="0.3" stroke="white" stroke-width="0.5"/><rect x="22.5" y="20" width="3" height="9" rx="0.5" fill="white"/><rect x="20" y="22.5" width="8" height="3" rx="0.5" fill="white"/><ellipse cx="24" cy="22" rx="18" ry="2.5" fill="${color}" fill-opacity="0.5" stroke="white" stroke-width="1"/><circle cx="24" cy="22" r="2" fill="${color}" stroke="white" stroke-width="1"/><rect x="22.5" y="35" width="3" height="8" rx="1" fill="${color}" stroke="white" stroke-width="1"/><ellipse cx="24" cy="43" rx="6" ry="1.5" fill="${color}" fill-opacity="0.5" stroke="white" stroke-width="0.8"/><line x1="16" y1="18" x2="16" y2="32" stroke="white" stroke-width="1.5" stroke-linecap="round"/><line x1="32" y1="18" x2="32" y2="32" stroke="white" stroke-width="1.5" stroke-linecap="round"/></g><defs><filter id="ms"><feDropShadow dx="0" dy="1" stdDeviation="2" flood-opacity="0.6"/></filter></defs></svg>`;
}

export function fixedWingSvg(color: string, size: number): string {
  return `<svg width="${size}" height="${size}" viewBox="0 0 48 48" fill="none" xmlns="http://www.w3.org/2000/svg"><g filter="url(#fs)"><path d="M24 2 C22.5 2 22 4 22 7 L22 40 C22 42 22.5 44 24 44 C25.5 44 26 42 26 40 L26 7 C26 4 25.5 2 24 2 Z" fill="${color}" stroke="white" stroke-width="1.5"/><ellipse cx="24" cy="7" rx="1.5" ry="3" fill="black" opacity="0.3" stroke="white" stroke-width="0.5"/><path d="M22 17 L3 26 L3 28 L22 23 Z" fill="${color}" stroke="white" stroke-width="1"/><path d="M26 17 L45 26 L45 28 L26 23 Z" fill="${color}" stroke="white" stroke-width="1"/><ellipse cx="12" cy="23" rx="1.5" ry="3" fill="${color}" stroke="white" stroke-width="0.8"/><ellipse cx="36" cy="23" rx="1.5" ry="3" fill="${color}" stroke="white" stroke-width="0.8"/><path d="M22.5 38 L14 42 L14 43.5 L22.5 40 Z" fill="${color}" stroke="white" stroke-width="0.8"/><path d="M25.5 38 L34 42 L34 43.5 L25.5 40 Z" fill="${color}" stroke="white" stroke-width="0.8"/><path d="M24 36 L24 44 L27 44 L26 37 Z" fill="${color}" stroke="white" stroke-width="0.8"/></g><defs><filter id="fs"><feDropShadow dx="0" dy="1" stdDeviation="2" flood-opacity="0.6"/></filter></defs></svg>`;
}

const defaultColors: Record<string, string> = {
  helicopter: '#3b82f6',
  medevac: '#ef4444',
  fixed_wing: '#facc15',
};

export function aircraftSvg(type: string, size = 48, color?: string): string {
  const c = color || defaultColors[type] || '#facc15';
  switch (type) {
    case 'medevac': return medevacSvg(c, size);
    case 'fixed_wing': return fixedWingSvg(c, size);
    default: return helicopterSvg(c, size);
  }
}
