import { apiFetch } from './client';

export async function postSdp(offer: RTCSessionDescriptionInit): Promise<RTCSessionDescriptionInit> {
  return apiFetch<RTCSessionDescriptionInit>('/sdp', {
    method: 'POST',
    signal: AbortSignal.timeout(15000),
    body: JSON.stringify(offer),
  });
}

export async function getIceServers(): Promise<RTCIceServer[]> {
  const resp = await apiFetch<{ iceServers: RTCIceServer[] }>('/ice-servers', {signal: AbortSignal.timeout(8000)});
  return resp.iceServers;
}
