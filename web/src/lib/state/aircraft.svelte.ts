export interface Aircraft {
  hex: string;
  callsign: string;
  lat: number;
  lon: number;
  alt_baro: number;
  gs: number;
  track: number;
  squawk: string;
  category: string;
  label: string;
  type: 'helicopter' | 'medevac' | 'fixed_wing';
  updated_at: number;
}

let aircraft = $state<Aircraft[]>([]);
const trails = new Map<string, [number, number][]>();
const MAX_TRAIL_POINTS = 200;

export function getAircraftState() {
  return {
    get aircraft() { return aircraft; },
    set aircraft(v: Aircraft[]) {
      for (const ac of v) {
        let trail = trails.get(ac.hex);
        if (!trail) {
          trail = [];
          trails.set(ac.hex, trail);
        }
        const last = trail[trail.length - 1];
        if (!last || last[0] !== ac.lat || last[1] !== ac.lon) {
          trail.push([ac.lat, ac.lon]);
          if (trail.length > MAX_TRAIL_POINTS) {
            trail.shift();
          }
        }
      }
      // Prune trails for aircraft no longer in the list
      const hexes = new Set(v.map(a => a.hex));
      for (const hex of trails.keys()) {
        if (!hexes.has(hex)) trails.delete(hex);
      }
      aircraft = v;
    },
    getTrail(hex: string): [number, number][] {
      return trails.get(hex) || [];
    },
    seedTrails(data: Record<string, { lat: number; lon: number }[]>) {
      for (const [hex, points] of Object.entries(data)) {
        const hexUpper = hex.toUpperCase();
        if (!trails.has(hexUpper)) {
          trails.set(hexUpper, points.map(p => [p.lat, p.lon]));
        }
      }
    },
  };
}
