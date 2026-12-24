import { getAppState } from '../state/app.svelte';

function getApiUrl(): string {
  return import.meta.env.VITE_API_URL ?? '';
}

export async function apiFetch<T>(path: string, options?: RequestInit): Promise<T> {
  const state = getAppState();
  const url = getApiUrl() + path;

  const headers: Record<string, string> = {
    'Content-Type': 'application/json',
    ...(state.apiKey ? { 'X-Api-Key': state.apiKey } : {}),
    ...((options?.headers as Record<string, string>) || {}),
  };

  const resp = await fetch(url, {
    ...options,
    headers,
  });

  if (!resp.ok) {
    throw new Error(`API error: ${resp.status} ${resp.statusText}`);
  }

  return resp.json();
}
