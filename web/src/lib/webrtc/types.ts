export interface TuneMessage {
  type: 'tune_tgids';
  live_replay: true;
  hold_ms: number;
  tgids: Record<number, number[]>;
  priority?: { system_id: number; tgid: number };
}

export interface Transmission {
  system_id: number;
  tgid: number;
  id: string;
  start_ms: number;
  duration_ms: number;
  live: boolean;
}

export interface ReplayState {
  request: number;
  calls: Transmission[];
  playing: (Transmission & { position_ms: number; paused: boolean }) | null;
}

export interface NowPlayingMessage {
  type: 'now_playing';
  replay?: ReplayState;
  active_tgid: number;
  active_system_id: number;
  active_source_id: number;
  priority_broadcast?: boolean;
}

export interface ActivityMessage {
  type: 'activity';
  replay?: ReplayState;
  activity: Record<number, Record<number, import('../api/types').ActivityItem>>;
  total_listeners: number;
  active_tgid?: number;
  active_system_id?: number;
  active_source_id?: number;
  priority_broadcast?: boolean;
}

export interface ChannelsTunedMessage {
  type: 'channels_tuned' | 'active_channel';
  tgids: Record<number, number[]>;
  priority: { system_id: number; tgid: number };
}

export interface RecordingsUpdatedMessage {
  type: 'recordings_updated';
  system_id: number;
  tgid: number;
  recordings: any[];
}

export interface IncidentsUpdatedMessage {
  type: 'incidents_updated';
  incidents: any[];
}

export interface TooManyChannelsMessage {
  type: 'too_many_channels';
  limit: number;
}

export interface TranscriptionUpdatedMessage {
  type: 'transcription_updated';
  correlation_id: string;
  system_id: number;
  tgid: number;
  timestamp: string;
  src_ids: string;
  transcription: string;
}

export interface SummaryUpdatedMessage {
  type: 'summary_updated';
  summaries: any[];
}

export interface AircraftUpdatedMessage {
  type: 'aircraft_updated';
  aircraft: any[];
}

export type DataChannelMessage =
  | ActivityMessage
  | NowPlayingMessage
  | ChannelsTunedMessage
  | RecordingsUpdatedMessage
  | IncidentsUpdatedMessage
  | SummaryUpdatedMessage
  | TooManyChannelsMessage
  | TranscriptionUpdatedMessage
  | AircraftUpdatedMessage;
