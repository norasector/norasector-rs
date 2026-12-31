export interface Channel {
  tgid: number;
  name: string;
  encrypted?: boolean;
  analog?: boolean;
  weak_signal?: boolean;
}

export interface Department {
  name: string;
  channels: Channel[];
}

export interface System {
  id: number;
  name?: string;
  departments: Record<string, Department>;
}

export interface Incident {
  incident_id: string;
  type: string;
  address: string;
  datetime: string;
  latitude: number;
  longitude: number;
  units: string[];
  active: boolean;
}

export interface Speaker {
  src: number;
  pos: number;
  tag?: string;
  emergency?: boolean;
  priority_broadcast?: boolean;
  broadcast_patch?: { origin: number; members: number[] };
}

export interface Recording {
  timestamp: string;
  file_url: string;
  length_ms: number;
  source_ids?: number[];
  speakers?: Speaker[];
  system_id?: number;
  tgid?: number;
  transcription?: string;
  correlation_id?: string;
}

/** Recordings keyed by system_id then tgid */
export type RecordingsMap = Record<string, Record<string, Recording[]>>;

export interface LayerZone {
  name: string;
  precinct?: string;
  sector?: string;
  geometry: GeoJSON.Geometry;
  tgids?: number[];
}

export interface LayerDepartment {
  name: string;
  website_url?: string;
  zones: LayerZone[];
}

export interface LayerResponse {
  departments: Record<string, LayerDepartment>;
}

/** Enriched channel with department/system info for display */
export interface ChannelInfo {
  tgid: number;
  name: string;
  department_name: string;
  system_id: number;
  encrypted?: boolean;
  analog?: boolean;
  weak_signal?: boolean;
}

/** Tuned channel for display in list */
export interface TunedChannel {
  system_id: number;
  tgid: number;
  name: string;
  department_name: string;
  last_seen_ms: number;
  source_id: number;
  weak_signal?: boolean;
  id: string;
  recordings: Recording[];
}

/** Activity item from datachannel */
export interface ActivityItem {
  ts?: string;
  tgid: number;
  system_id: number;
  last_seen_ms: number;
  source_id?: number;
}

/** Shared callback type for tuning a channel */
export type TuneChannelHandler = (detail: { system_id: number; tgid: number; addOnly: boolean }) => void;

/** Shared callback type for setting priority channel */
export type SetPriorityHandler = (detail: { system_id: number; tgid: number }) => void;
