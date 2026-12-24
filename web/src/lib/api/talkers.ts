import { primarySystem } from './systems';
import { apiFetch } from './client';

export interface TalkerAlias {
  id: number;
  system_id: number;
  src_id: number;
  alias: string;
  role?: string;
  department?: string;
  notes?: string;
  confirmed_at: string;
}

export interface EvidenceRecording {
  file_url: string;
  transcription: string;
  tgid: number;
  timestamp: string;
}

export interface TalkerProposal {
  id: number;
  system_id: number;
  src_id: number;
  proposed_alias: string;
  proposed_role?: string;
  proposed_department?: string;
  confidence: number;
  reasoning: string;
  evidence_recordings: EvidenceRecording[];
  status: string;
  created_at: string;
  reviewed_at?: string;
  reviewer_notes?: string;
}

export interface SrcRecording {
  system_id: number;
  tgid: number;
  timestamp: string;
  length_ms: number;
  file_url: string;
  source_ids: number[];
  transcription?: string;
}

interface RecordingsResponse {
  recordings: SrcRecording[];
  next_cursor?: string;
  has_more: boolean;
}

export async function fetchRecordingsForSrcId(
  apiKey: string,
  systemId: number,
  srcId: number,
  limit = 20,
): Promise<SrcRecording[]> {
  const url = `/api/transcribe/recordings?system_id=${systemId}&single_src=true&src_id_min=${srcId}&src_id_max=${srcId}&has_transcription=true&limit=${limit}`;
  const resp = await apiFetch<RecordingsResponse>(url, {
    headers: { 'X-Api-Key': apiKey },
  });
  return resp.recordings;
}

export async function createAlias(
  apiKey: string,
  srcId: number,
  alias: string,
  role = '',
  department = '',
  systemId = primarySystem,
): Promise<void> {
  await apiFetch('/api/talkers/aliases', {
    method: 'POST',
    headers: { 'X-Api-Key': apiKey },
    body: JSON.stringify({ system_id: systemId, src_id: srcId, alias, role, department }),
  });
}

export async function fetchAliases(): Promise<TalkerAlias[]> {
  return apiFetch<TalkerAlias[]>('/api/talkers/aliases');
}

export async function fetchProposals(apiKey: string, status = 'pending', page = 1, pageSize = 20): Promise<TalkerProposal[]> {
  const url = `/api/talkers/proposals?status=${status}&page=${page}&page_size=${pageSize}`;
  return apiFetch<TalkerProposal[]>(url, {
    headers: { 'X-Api-Key': apiKey },
  });
}

export async function reviewProposal(
  apiKey: string,
  id: number,
  action: 'approve' | 'reject',
  notes?: string,
  aliasOverride?: string,
): Promise<void> {
  await apiFetch(`/api/talkers/proposals/${id}/review`, {
    method: 'POST',
    headers: { 'X-Api-Key': apiKey },
    body: JSON.stringify({
      action,
      notes: notes || '',
      alias_override: aliasOverride || '',
    }),
  });
}
