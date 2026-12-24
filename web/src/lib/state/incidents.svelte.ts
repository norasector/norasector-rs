import type { Incident } from '../api/types';

let incidents = $state<Incident[]>([]);

export function getIncidentsState() {
  return {
    get incidents() { return incidents; },
    set incidents(v: Incident[]) { incidents = v; },
  };
}
