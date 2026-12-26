import site from '../site.json';

interface Support {
  url: string;
  title: string;
  headline: string;
  paragraphs: string[];
  label: string;
}

function readSupport(config: Support | null): Support | null {
  if (!config || !URL.canParse(config.url) || new URL(config.url).protocol !== 'https:') {
    return null;
  }
  return config;
}

export const support = readSupport(site.support);

export function speakerLabel(alias?: string, channel?: string): string | undefined {
  const prefix = site.dispatchPrefix;
  if (prefix && alias === 'Dispatch' && channel?.startsWith(prefix + ' ')) {
    return channel.slice(prefix.length + 1) + ' Dispatch';
  }
  return alias;
}
