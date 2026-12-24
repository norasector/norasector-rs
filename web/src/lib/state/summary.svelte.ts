export interface Summary {
  system_id: number;
  group_name: string;
  summary: string;
  transcription_count: number;
  window_start: string;
  window_end: string;
  created_at: string;
}

let summaries = $state<Summary[]>([]);

export function getSummaryState() {
  return {
    get summaries() { return summaries; },
    set summaries(v: Summary[]) { summaries = v; },
  };
}
