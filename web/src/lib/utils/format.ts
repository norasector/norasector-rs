export function formatTimeDiff(seconds: number): string {
  if (seconds / 3600 > 1) {
    return Math.floor(seconds / 3600) + 'h';
  } else if (seconds / 60 > 1) {
    return Math.floor(seconds / 60) + 'm';
  }
  return seconds + 's';
}

export function colorForTimestamp(timeInSecs: number): string {
  if (timeInSecs < 60) {
    return 'red';
  } else if (timeInSecs < 300) {
    return 'purple';
  }
  return 'cyan';
}

export function timeDiffSeconds(isoTimestamp: string): number {
  return Math.floor((Date.now() - new Date(isoTimestamp).getTime()) / 1000);
}

export function formatTime(isoTimestamp: string): string {
  const d = new Date(isoTimestamp);
  return d.toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit', hour12: true });
}

export function formatDateTime(isoTimestamp: string): string {
  const d = new Date(isoTimestamp);
  return d.toLocaleString('en-US', {
    month: '2-digit',
    day: '2-digit',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  });
}

export function formatRelativeTime(isoTimestamp: string): string {
  const seconds = timeDiffSeconds(isoTimestamp);
  if (seconds < 60) return 'just now';
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m ago`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)}h ago`;
  return `${Math.floor(seconds / 86400)}d ago`;
}
