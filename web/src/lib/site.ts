import site from '../site.json';

interface Support {
  url: string;
  title: string;
  headline: string;
  paragraphs: string[];
  label: string;
}

interface Feature {
  url: string;
  title: string;
}

function httpsLink<T extends { url: string }>(config?: T | null): T | null {
  if (!config || !URL.canParse(config.url) || new URL(config.url).protocol !== 'https:') {
    return null;
  }
  return config;
}

export const support = httpsLink<Support>(site.support);
const story = httpsLink<Feature>(site.feature);
export const feature = story?.title?.trim() ? story : null;
export const citywideDispatch: Record<string, number[]> = site.citywideDispatch;

export function speakerLabel(alias?: string, channel?: string): string | undefined {
  const prefix = site.dispatchPrefix;
  if (prefix && alias === 'Dispatch' && channel?.startsWith(prefix + ' ')) {
    return channel.slice(prefix.length + 1) + ' Dispatch';
  }
  return alias;
}
