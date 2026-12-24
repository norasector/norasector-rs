export interface TuneMessage {
  type: 'tune_tgids';
  tgids: Record<number, number[]>;
  priority?: { system_id: number; tgid: number };
}

export interface NowPlayingMessage {
  type: 'now_playing';
  active_tgid: number;
  active_system_id: number;
  active_source_id: number;
}

export interface ActivityMessage {
  type: 'activity';
  activity: Record<number, Record<number, import('../api/types').ActivityItem>>;
  total_listeners: number;
  active_tgid?: number;
  active_system_id?: number;
  active_source_id?: number;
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
