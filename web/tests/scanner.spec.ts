import { test, expect, type Page } from '@playwright/test';

// Only the network, clock-independent radio events and platform media signals
// are simulated. Exercise the real Svelte tree, controller and data handlers.
async function openScanner(page: Page, blocked = false, preload = false) {
  await page.addInitScript((blocked) => {
    localStorage.setItem('norasector:auto-connect', '1');
    localStorage.setItem('audioEnabled', 'false'); // Legacy pause must not silence auto-connect.
    if (!localStorage.tunedChannels) localStorage.setItem('tunedChannels', JSON.stringify({ 939: [205] }));
    const w = window as any;
    const playing = new Set<HTMLMediaElement>();
    // Keep media loading simulated while recording which response became the playback URL.
    URL.createObjectURL = (data: Blob) => '/' + data.type.split('/')[1];
    Object.defineProperties(HTMLMediaElement.prototype, {
      paused: {
        get() {
          return !playing.has(this);
        },
      },
      ended: {
        get() {
          return this.dataset.ended === 'yes';
        },
      },
      play: {
        value: async function () {
          if (blocked) {
            blocked = false;
            throw new DOMException('Tap required', 'NotAllowedError');
          }
          this.dataset.ended = 'no';
          playing.add(this);
          this.dispatchEvent(new Event('playing'));
        },
      },
      pause: {
        value: function () {
          playing.delete(this);
          this.dispatchEvent(new Event('pause'));
        },
      },
    });
    w.radio = {
      state: () => Array.from(playing).filter(el => !el.muted).map(el => el.srcObject ? 'live' : 'clip'),
      finish: () => {
        const el = document.querySelectorAll('audio')[1];
        playing.delete(el);
        el.dataset.ended = 'yes';
        el.dispatchEvent(new Event('ended'));
      },
      connections: 0,
    };
    w.RTCPeerConnection = class {
      constructor(config: RTCConfiguration) { w.radio.transport = config.iceTransportPolicy; }
      iceConnectionState = 'connected';
      outgoing: any = new (class {
        readyState = 'open';
        send(raw: string) {
          const tune = JSON.parse(raw);
          w.radio.priority = tune.priority;
          w.radio.event({ ...tune, type: 'channels_tuned' });
        }
      })();
      addTransceiver() {}
      close() {}
      createDataChannel() {
        return this.outgoing;
      }
      createOffer() {
        return { type: 'offer' };
      }
      setLocalDescription() {}
      setRemoteDescription() {
        w.radio.connections++;
        if (w.radio.stalls > 0) {
          this.outgoing.readyState = 'connecting';
          w.radio.stalls--;
          return;
        }
        const peer = this as any;
        w.radio.failIce = () => {
          peer.iceConnectionState = 'failed';
          peer.oniceconnectionstatechange();
        };
        const incoming: any = {};
        w.radio.event = (data: any) => incoming.onmessage({ data: JSON.stringify(data) });
        w.radio.identity = (data: any) => (this.outgoing as any).onmessage({ data: JSON.stringify(data) });
        w.radio.disconnect = () => incoming.onclose();
        peer.ondatachannel({ channel: incoming });
        const receiver = {
          track: w.testTrack,
          getStats: async () => [{ type: 'inbound-rtp', kind: 'audio', audioLevel: w.radio.level }],
        };
        peer.ontrack({ receiver, streams: [new MediaStream()], track: { kind: 'audio' } });
        peer.oniceconnectionstatechange();
        this.outgoing.onopen();
      }
    };
  }, blocked);
  const initial = {
    timestamp: new Date(Date.now() - 30000).toISOString(),
    file_url: '/initial',
    length_ms: 8000,
    transcription: preload ? undefined : 'Earlier call',
  };
  await page.route('**/*', async (route) => {
    const u = new URL(route.request().url());
    if (u.hostname !== '127.0.0.1') return route.abort();
    let json: unknown;
    if (u.pathname === '/api/region') json = {
      systems: [939, 2508],
      region: {
        name: 'Test region', center: [47.63, -122.35], zoom: 11, layers: {939: ['police']},
        aliases: {'939:205': 'SPD North', '939:209': 'SPD East'},
        presets: [{name: 'dispatch', label: 'Dispatch', tgids: {939: [205]}}],
      },
    };
    else if (u.pathname === '/sdp') json = { type: 'answer', sdp: '' };
    else if (u.pathname === '/ice-servers') json = { iceServers: [{ urls: ['turn:example.invalid'] }] };
    else if (u.pathname.includes('/layers/')) json = {
      departments: { north: { name: 'North district', zones: [{
        name: 'Lake sector', tgids: [205],
        geometry: { type: 'Polygon', coordinates: [[
          [-122.39, 47.6], [-122.31, 47.6], [-122.31, 47.66], [-122.39, 47.66], [-122.39, 47.6],
        ]] },
      }] } },
    };
    else if (u.pathname.startsWith('/systems/'))
      json = [
        {
          id: 939,
          departments: {
            'Seattle Police': {
              channels: [
                { name: 'Dispatch North', tgid: 205 },
                { name: 'Dispatch East', tgid: 209 },
              ],
            },
          },
        },
      ];
    else if (preload && u.pathname === '/api/recordings/recent')
      json = [
        { ...initial, system_id: 939, tgid: 205, transcription: 'Earlier call' },
        {
          ...initial,
          system_id: 939,
          tgid: 205,
          timestamp: new Date(Date.now() - 70000).toISOString(),
          file_url: '/new',
          transcription: 'Older transcript',
        },
      ];
    else if (u.pathname === '/api/talkers/aliases') json = [{ system_id: 939, src_id: 42, alias: 'North Dispatch' }];
    else if (u.pathname.startsWith('/recordings/')) json = { 939: { 205: [initial] } };
    else if (/^\/(api\/|activity\/|incidents|summary)/.test(u.pathname)) json = [];
    else if (['/initial', '/new'].includes(u.pathname))
      return route.request().resourceType() === 'fetch'
        ? route.fulfill({ body: 'test', contentType: 'audio' + u.pathname })
        : undefined; // media response intentionally pending
    else return route.fallback();
    await route.fulfill({ json });
  });
  await page.goto('/', { waitUntil: 'domcontentloaded' });
  await expect(page.locator('.times button').first()).toBeVisible();
  await expect(page.locator('.deck .waveform')).toBeVisible();
  await expect(page.locator('.deck')).not.toContainText('Earlier call');
}
const output = (page: Page) => page.evaluate(() => (window as any).radio.state());
const event = (page: Page, data: object) => page.evaluate((d) => (window as any).radio.event(d), data);

test('summaries open directly from mobile navigation without interrupting live audio', async ({ page }) => {
  await openScanner(page);
  const nav = page.getByRole('navigation');
  for (const width of [390, 320]) {
    await page.setViewportSize({ width, height: 720 });
    await expect(nav.getByRole('button')).toHaveCount(5);
    expect(await nav.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  }
  const blotter = nav.getByRole('button').last();
  await expect(blotter).toHaveAccessibleName('Blotter');
  await blotter.tap();
  await expect(blotter).toHaveAttribute('aria-current', 'page');
  await expect(page.getByRole('heading', { name: 'Radio summaries' })).toBeVisible();
  expect(await output(page)).toEqual(['live']);
  await nav.getByRole('button', { name: 'Live' }).tap();
  await expect(page.locator('.deck .waveform')).toBeVisible();
});

test('lock screen artwork stays available across live, replay and return', async ({ page }) => {
  await openScanner(page);
  const metadata = () => page.evaluate(() => {
    const info = navigator.mediaSession.metadata;
    return [info?.title, info?.artwork[0]?.src];
  });
  const logo = new URL('/icons/norasector-512.png', page.url()).href;
  await event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 205 });
  await expect.poll(metadata).toEqual([expect.stringContaining('SPD North'), logo]);
  expect(await page.evaluate(async (src) => {
    const image = new Image();
    image.src = src;
    await image.decode();
    return [image.naturalWidth, image.naturalHeight];
  }, logo)).toEqual([512, 512]);
  await page.locator('.times button').first().tap();
  await expect.poll(metadata).toEqual(['Replay · SPD North', logo]);
  await page.getByRole('button', { name: 'Go live' }).tap();
  await expect.poll(metadata).toEqual([expect.stringMatching(/^SPD North/), logo]);
});

test('live → silence → playable recording → transcript during replay', async ({ page }) => {
  await openScanner(page);
  const channel = { system_id: 939, tgid: 205 };
  await event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 205 });
  await expect(page.locator('.deck')).toContainText('On air');
  await expect(page.locator('.deck')).not.toContainText('Earlier call');
  const top = () => page.locator('.times button').first().evaluate(el => el.getBoundingClientRect().top);
  const liveTop = await top();
  await event(page, { type: 'activity', activity: {} });
  await expect(page.locator('.deck .status')).toHaveText('Scanning');
  await expect(page.locator('.deck')).not.toContainText('Waiting for recording');
  expect(await top()).toBe(liveTop);
  const recording = {
    timestamp: new Date().toISOString(),
    file_url: '/new',
    length_ms: 7500,
    correlation_id: 'new',
  };
  await event(page, { type: 'recordings_updated', ...channel, recordings: [recording] });
  await expect(page.locator('.times button')).toHaveCount(2);
  await expect(page.locator('.deck')).not.toContainText('Last recording');
  await page.locator('.times button').first().tap();
  await expect.poll(() => output(page)).toEqual(['clip']);
  await expect(page.locator('.deck')).toContainText('No transcript yet');
  await event(page, {
    type: 'transcription_updated',
    ...channel,
    correlation_id: 'new',
    transcription: 'North clear',
  });
  await event(page, { type: 'recordings_updated', ...channel, recordings: [recording] });
  await expect(page.locator('.deck')).toContainText('North clear');
  expect(await top()).toBe(liveTop);
  await page.getByRole('button', { name: 'Recordings', exact: true }).tap();
  await expect(page.locator('.record')).toHaveCount(2);
  await expect(page.locator('.record').first()).toContainText('North clear');
  await expect.poll(() => output(page)).toEqual(['clip']);
  await page.evaluate(() => (window as any).radio.finish());
  await expect.poll(() => output(page)).toEqual(['live']);
});

test('blocked autoplay is recoverable and replay respects a manual pause', async ({ page }) => {
  await openScanner(page, true);
  const start = page.locator('.deck .signal').getByRole('button', { name: 'Tap to listen' });
  const tip = start.locator('span');
  await expect(tip).toBeVisible();
  await expect(tip).not.toHaveCSS('animation-name', 'none');
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await expect(tip).toHaveCSS('animation-name', 'none');
  const wave = await page.locator('.deck .signal').boundingBox();
  const prompt = await tip.boundingBox();
  expect(Math.abs(prompt!.y + prompt!.height / 2 - wave!.y - wave!.height / 2)).toBeLessThan(2);
  // A tap far outside the waveform must start audio without opening the recording.
  const row = await page.locator('.times button').first().boundingBox();
  await page.touchscreen.tap(row!.x + 10, row!.y + 10);
  await expect(tip).toHaveCount(0);
  await expect.poll(() => output(page)).toEqual(['live']);
  await page.getByRole('button', { name: 'Recordings', exact: true }).tap();
  expect(await output(page)).toEqual(['live']);
  await page.getByRole('button', { name: 'Pause', exact: true }).tap();
  await page.locator('.record').first().tap();
  await expect.poll(() => output(page)).toEqual(['clip']);
  await page.evaluate(() => (window as any).radio.finish());
  await expect.poll(() => output(page)).toEqual([]);
  await expect(page.locator('.player')).toContainText('Paused');
  await expect(tip).toHaveCount(0);
});

test('reconnect and resize preserve replay until Go live', async ({ page }) => {
  await openScanner(page);
  await page.locator('.times button').first().tap();
  await page.evaluate(() => (window as any).radio.disconnect());
  await expect.poll(() => page.evaluate(() => (window as any).radio.connections)).toBe(2);
  await page.setViewportSize({ width: 1100, height: 780 });
  await expect(page.getByRole('separator')).toBeVisible();
  await expect(page.locator('.leaflet-container')).toBeVisible();
  expect(await output(page)).toEqual(['clip']);
  await page.getByText('Go live').tap();
  await expect.poll(() => output(page)).toEqual(['live']);
  await page.setViewportSize({ width: 320, height: 700 });
  await expect(page.getByRole('separator')).toHaveCount(0);
  await expect(page.locator('.leaflet-container')).toHaveCount(0);
  expect(await page.locator('.content').evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
});

test('the base scanner has neutral About content and no donation prompts', async ({ page }) => {
  await openScanner(page);
  await expect(page.getByRole('link', { name: /Donate/ })).toHaveCount(0);
  await page.getByRole('button', { name: 'NoraSector menu' }).tap();
  await expect(page.getByRole('button', { name: /Support NoraSector/ })).toHaveCount(0);
  await page.getByRole('button', { name: 'About', exact: true }).tap();
  await expect(page.getByRole('link', { name: /Get the source/ })).toBeVisible();
  await expect(page.getByRole('button', { name: /Support NoraSector/ })).toHaveCount(0);
});

test('a site article opens from the menu without appearing on Live or interrupting audio', async ({ page, context }) => {
  const feature = { title: 'Our scanner story', url: 'https://example.org/story' };
  // Provide a site overlay to the Vite dev server without a private checkout.
  await page.route('**/src/site.json*', route => route.fulfill({
    contentType: 'text/javascript',
    body: `export default ${JSON.stringify({ feature, support: null, dispatchPrefix: '' })};`,
  }));
  await context.route(feature.url, route => route.fulfill({ contentType: 'text/html', body: '<title>Story</title>' }));
  await openScanner(page);
  const story = page.getByRole('link', { name: /Our scanner story/ });
  await expect(story).toHaveCount(0);
  await page.getByRole('button', { name: 'NoraSector menu' }).tap();
  await expect(story).toHaveAttribute('href', feature.url);
  const [post] = await Promise.all([page.waitForEvent('popup'), story.tap()]);
  await expect(post).toHaveURL(feature.url);
  await post.close();
  expect(await output(page)).toEqual(['live']);
});

test('channel search, pin and history survive a reload without interrupting live audio', async ({ page }) => {
  await openScanner(page);
  await page.getByRole('button', { name: 'Pin SPD North' }).tap();
  await page.getByRole('button', { name: 'Channels', exact: true }).tap();
  await page.getByRole('searchbox').fill('SPD East');
  await page.getByText('Dispatch East', { exact: true }).tap();
  await expect.poll(() => page.evaluate(() => localStorage.tunedChannels)).toContain('209');
  await page.reload({ waitUntil: 'domcontentloaded' });
  await expect(page.getByRole('button', { name: 'Pin SPD North' })).toHaveAttribute('aria-pressed', 'true');
  await page.getByText('SPD East ›', { exact: true }).tap();
  await expect(page.getByLabel('Recording channel')).toHaveValue('939:209');
  await expect.poll(() => output(page)).toEqual(['live']);
});

test('oldest first hands off between recordings and returns to live only once', async ({ page }) => {
  await openScanner(page);
  await event(page, {
    type: 'recordings_updated',
    system_id: 939,
    tgid: 205,
    recordings: [{ file_url: '/new', timestamp: new Date().toISOString(), length_ms: 9000 }],
  });
  await page.getByRole('button', { name: 'Recordings', exact: true }).tap();
  await page.getByText('Play oldest first', { exact: false }).tap();
  const replay = page.locator('audio').nth(1);
  await expect(replay).toHaveAttribute('src', '/initial');
  await page.evaluate(() => (window as any).radio.finish());
  await expect(replay).toHaveAttribute('src', '/new');
  await expect.poll(() => output(page)).toEqual(['clip']);
  await page.evaluate(() => (window as any).radio.finish());
  await expect.poll(() => output(page)).toEqual(['live']);
});

test('preloads transcripts on Live and shows the selected recording during replay', async ({ page }) => {
  let requests = 0;
  page.on('request', (req) => {
    if (new URL(req.url()).pathname === '/api/recordings/recent') requests++;
  });
  await openScanner(page, false, true);
  await page.locator('.times button').nth(1).tap();
  await expect(page.locator('.deck')).toContainText('Older transcript');
  await page.getByRole('button', { name: 'Recordings', exact: true }).tap();
  await expect(page.locator('.record')).toHaveCount(2);
  expect(requests).toBe(1);
  expect(await output(page)).toEqual(['clip']);
});

test('recording shortcuts use the original one- and five-minute color boundaries', async ({ page }) => {
  const now = Date.now();
  await page.clock.setFixedTime(now);
  await openScanner(page);
  const first = page.locator('.times button').first();
  const token = (color: string) => first.evaluate((el, color) => {
    const sample = document.createElement('span');
    sample.style.color = 'var(--color-' + color + '-400)';
    el.append(sample);
    const result = getComputedStyle(sample).color;
    sample.remove();
    return result;
  }, color);
  await expect(first).toHaveClass(/text-red-400/);
  await expect(first).toHaveCSS('color', await token('red'));
  await page.clock.setFixedTime(now + 31000);
  await expect(first).toHaveClass(/text-purple-400/);
  await expect(first).toHaveCSS('color', await token('purple'));
  await page.clock.setFixedTime(now + 271000);
  await expect(first).toHaveClass(/text-cyan-400/);
  await expect(first).toHaveCSS('color', await token('cyan'));
});

// A full-scale sample reaches y=2 and y=46 with horizontal Bézier tangents.
const fullPeak = / 2C[\d.]+ 2 [\d.]+ 46 [\d.]+ 46/;

test('the first completed PCM window is visible on its first painted frame', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as any;
    w.testTrack = {};
    w.MediaStream = class extends MediaStream { constructor() { super(); } };
    w.AudioContext = class {
      state = 'running';
      sampleRate = 48000;
      get currentTime() { return w.radio?.time ?? 0; }
      createMediaStreamSource() { return { connect() {}, disconnect() {} }; }
      createAnalyser() {
        return { getFloatTimeDomainData(buffer: Float32Array) {
          buffer[buffer.length - 100] = 1;
          buffer[buffer.length - 50] = -1;
        } };
      }
    };
  });
  await openScanner(page);
  const wave = page.locator('.waveform');
  await expect(wave).toHaveAttribute('data-source', 'pcm');
  const edge = await wave.evaluate(svg => new Promise<number>(resolve => {
    const observer = new MutationObserver(() => {
      const path = svg.querySelector('path');
      if (!path?.getAttribute('d')) return;
      observer.disconnect();
      resolve(path.getBBox().x + path.getBBox().width + path.transform.baseVal.getItem(0).matrix.e);
    });
    observer.observe(svg, { subtree: true, attributes: true });
    (window as any).radio.time = 0.09;
  }));
  expect(edge).toBeLessThanOrEqual(256);
  expect(edge).toBeGreaterThan(240);
});

test('waveform shows measured levels, scrolls into silence and stays mounted on pause', async ({ page }) => {
  await openScanner(page);
  await event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 205 });
  await expect(page.locator('.deck')).toContainText('On air');
  const fill = page.locator('.waveform path');
  await expect(fill).toHaveCount(0);
  const height = () => page.locator('.deck').evaluate(el => el.getBoundingClientRect().height);
  const initial = await height();
  await page.evaluate(() => ((window as any).radio.level = 0));
  await expect(fill).toHaveAttribute('d', '');
  await page.evaluate(() => ((window as any).radio.level = 1));
  await expect(fill).toHaveAttribute('d', fullPeak);
  expect(await height()).toBe(initial);
  // Track the first measured peak across frames, including sample arrivals.
  const positions = await fill.evaluate(async (path: SVGPathElement) => {
    const xs: number[] = [];
    for (let i = 0; i < 24; i++) {
      await new Promise(requestAnimationFrame);
      xs.push(path.getPointAtLength(0).x + path.transform.baseVal.getItem(0).matrix.e);
    }
    return xs;
  });
  expect(new Set(positions).size).toBeGreaterThan(8);
  expect(positions).toEqual([...positions].sort((a, b) => b - a));
  await page.evaluate(() => ((window as any).radio.level = 0));
  await expect(fill).toHaveAttribute('d', '', { timeout: 7000 });
  await page.getByRole('button', { name: 'Pause', exact: true }).tap();
  await expect(fill).toHaveCount(1);
  expect(await height()).toBe(initial);
});

test('on-air highlight follows the tuner and pin transfers exclusive tuner priority', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.tunedChannels ||= JSON.stringify({ 939: [205, 209] });
    localStorage['norasector:pin'] ||= '939:205';
  });
  await openScanner(page);
  const rows = page.locator('.channel');
  const active = page.locator('.channel.speaking');
  await expect(rows.first()).toContainText('SPD North');
  await event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 209 });
  await expect(active).toContainText('SPD East');
  await expect(rows.first()).toContainText('SPD North');
  await page.locator('.deck').getByRole('button', { name: 'Pin SPD East' }).tap();
  await expect(rows.first()).toContainText('SPD East');
  await expect(rows.locator('[aria-pressed=true]')).toHaveCount(1);
  expect(await page.evaluate(() => (window as any).radio.priority)).toEqual({ system_id: 939, tgid: 209 });
  await event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 205 });
  await expect(active).toContainText('SPD North');
  await expect(rows.first()).toContainText('SPD East');
  await event(page, { type: 'activity', activity: {} });
  await expect(active).toHaveCount(0);
  await page.reload({ waitUntil: 'domcontentloaded' });
  await expect(rows.locator('[aria-pressed=true]')).toHaveCount(1);
  expect(await page.evaluate(() => (window as any).radio.priority)).toEqual({ system_id: 939, tgid: 209 });
  await rows.getByRole('button', { name: 'Pin SPD East' }).tap();
  expect(await page.evaluate(() => (window as any).radio.priority)).toEqual({ system_id: 0, tgid: 0 });
  await expect(rows.locator('[aria-pressed=true]')).toHaveCount(0);
  await expect(rows.first()).toContainText('SPD North');
  await expect.poll(() => output(page)).toEqual(['live']);
});

test('live waveform keeps its peaks across channel changes and brief silence', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.tunedChannels = JSON.stringify({ 939: [205, 209] });
  });
  await openScanner(page);
  const speak = (tgid: number) =>
    event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: tgid });
  await page.evaluate(() => ((window as any).radio.level = 1));
  await speak(205);
  const path = page.locator('.waveform path');
  await expect(path).toHaveAttribute('d', fullPeak);
  const first = await path.elementHandle();
  const dividers = page.locator('.waveform g line');
  await expect(dividers).toHaveCount(0);
  await page.evaluate(() => ((window as any).radio.level = 0));
  await speak(209);
  await expect(page.locator('.deck h1')).toHaveText('SPD East');
  await expect(dividers).toHaveCount(1);
  await expect(path).toHaveAttribute('d', fullPeak);
  await event(page, { type: 'activity', activity: {} });
  await expect(page.locator('.deck .status')).toHaveText('Last heard');
  await expect(page.locator('.deck h1')).toHaveText('SPD East');
  await expect(page.locator('.waveform')).toBeVisible();
  await expect(dividers).toHaveCount(1);
  await speak(205);
  await expect(dividers).toHaveCount(2);
  await expect(page.locator('.deck h1')).toHaveText('SPD North');
  expect(await path.evaluate((node, original) => node === original, first)).toBe(true);
  await expect(path).toHaveAttribute('d', fullPeak);
});

test('active channels show recent activity and tune with one tap', async ({ page }) => {
  await openScanner(page);
  const east = { system_id: 939, tgid: 209, last_seen_ms: 80 };
  const update = (ms: number) => event(page, {
    type: 'activity',
    activity: { 939: { 209: { ...east, last_seen_ms: ms } } },
  });
  await update(80);
  const row = page.getByRole('button', { name: 'Tune to SPD East, Seattle Police' });
  await expect(row).toHaveClass(/speaking/);
  await expect(row).toContainText('Now');
  await update(2200);
  await expect(row).toContainText('2s ago');
  await expect(row).not.toHaveClass(/speaking/);
  await row.tap();
  await expect(row).toHaveCount(0);
  await expect(page.locator('.channel')).toHaveCount(2);
  await expect.poll(() => output(page)).toEqual(['live']);
});

test('live IDs filter recordings and replay follows timed speaker changes', async ({ page }) => {
  await openScanner(page);
  const channel = { system_id: 939, tgid: 205 };
  const radio = (source_id: number) => event(page, {
    type: 'activity', active_system_id: 939, active_tgid: 205,
    activity: { 939: { 205: { ...channel, source_id, last_seen_ms: 12 } } },
  });
  const deck = page.locator('.deck');
  await radio(77);
  await expect(deck).toContainText('#77');
  await page.setViewportSize({ width: 320, height: 700 });
  await radio(42);
  await expect(deck).toContainText('North Dispatch');
  await expect(deck).not.toContainText('#77');
  await expect(deck).not.toContainText('#42');
  expect(await deck.evaluate(el => el.scrollWidth - el.clientWidth)).toBe(0);
  const pin = page.locator('.channel [aria-pressed]').first();
  expect(await pin.innerText()).toBe('');
  expect(await pin.evaluate(el => el.clientHeight)).toBeGreaterThan(70);
  const speaker = await deck.locator('.speakers').boundingBox();
  const title = await deck.locator('h1').boundingBox();
  expect(speaker!.y + speaker!.height).toBeLessThanOrEqual(title!.y);
  const clip = { timestamp: new Date().toISOString(), file_url: '/new', length_ms: 8000 };
  const update = { type: 'recordings_updated', ...channel };
  await event(page, { ...update, recordings: [{ ...clip, speakers: [
    { src: 42, pos: 0 }, { src: 77, pos: 2, tag: 'Patrol', emergency: true },
  ] }] });
  await event(page, { ...update, recordings: [clip] });
  await deck.getByRole('button', { name: /North Dispatch/ }).tap();
  await expect(page.locator('.record')).toHaveCount(1);
  await expect(page.getByText('Speaker North Dispatch ×')).toBeVisible();
  await expect.poll(() => output(page)).toEqual(['live']);
  await page.locator('.record').tap();
  await expect(page.locator('.speakers [aria-current]')).toContainText('North Dispatch');
  await page.locator('audio').nth(1).evaluate((el: HTMLAudioElement) => {
    Object.defineProperty(el, 'currentTime', { value: 3 });
    el.dispatchEvent(new Event('timeupdate'));
  });
  await expect(page.locator('.speakers [aria-current]')).toContainText('Patrol');
  await expect(page.locator('.speakers')).toContainText('SOS');
  await page.getByRole('button', { name: 'Live', exact: true }).tap();
  await expect(deck.locator('.speakers')).toContainText('North Dispatch');
  await expect(deck.locator('.waveform')).toHaveCSS('opacity', '1');
});


test('auto-connect starts live audio after a saved pause and reload restores the waveform', async ({ page }) => {
  await openScanner(page);
  await expect.poll(() => output(page)).toEqual(['live']);
  await page.getByRole('button', { name: 'Pause', exact: true }).tap();
  await expect.poll(() => output(page)).toEqual([]);
  await page.reload({ waitUntil: 'domcontentloaded' });
  await expect(page.locator('.deck .status')).toHaveText('Scanning');
  await expect.poll(() => output(page)).toEqual(['live']);
  await page.evaluate(() => ((window as any).radio.level = 1));
  await event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 205 });
  await expect(page.locator('.deck .status')).toHaveText('On air');
  await expect(page.locator('.waveform path')).toHaveAttribute('d', fullPeak);
});

test('Back exits a shortcut replay and returns from history to the Live scroll position', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 520 });
  await openScanner(page);
  const back = page.getByRole('button', { name: 'Back', exact: true });
  await page.locator('.times button').first().tap();
  await back.tap();
  await expect.poll(() => output(page)).toEqual(['live']);
  const scroll = () => page.locator('.content').evaluate(el => el.scrollTop);
  await page.locator('.content').evaluate(el => (el.scrollTop = 120));
  const top = await scroll();
  expect(top).toBeGreaterThan(0);
  await page.locator('.channel .title').first().tap();
  await back.tap();
  await expect.poll(scroll).toBe(top);
  await page.getByRole('button', { name: 'Recordings', exact: true }).tap();
  await expect(back).toHaveCount(0);
});

test('swipe left exposes Remove without retuning until confirmed', async ({ page, browserName }) => {
  await page.addInitScript(() => {
    localStorage.tunedChannels = JSON.stringify({ 939: [205, 209] });
    localStorage['norasector:pin'] = '939:205';
  });
  await openScanner(page);
  const row = page.locator('.swipe').first();
  const remove = row.getByRole('button', { name: 'Remove SPD North from my channels' });
  await expect(remove).not.toBeInViewport();
  if (browserName === 'chromium') {
    const client = await page.context().newCDPSession(page);
    const box = (await row.boundingBox())!;
    const y = box.y + box.height / 2;
    for (let x = 260; x >= 100; x -= 20) {
      await client.send('Input.dispatchTouchEvent', {
        type: x === 260 ? 'touchStart' : 'touchMove', touchPoints: [{ x, y }],
      });
    }
    await client.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  } else {
    await row.evaluate(el => el.scrollLeft = el.scrollWidth);
  }
  await expect(remove).toBeInViewport({ ratio: 0.95 });
  await expect(page.locator('.channel')).toHaveCount(2);
  await remove.tap();
  await expect(page.locator('.channel')).toHaveCount(1);
  await expect(page.locator('.channel')).toContainText('SPD East');
  expect(await page.evaluate(() => (window as any).radio.priority)).toEqual({ system_id: 0, tgid: 0 });
  await expect.poll(() => output(page)).toEqual(['live']);
});

test.describe('mouse navigation', () => {
  test.use({ hasTouch: false, isMobile: false, viewport: { width: 1280, height: 800 } });
  test('Remove is visible without swiping and leaves the other channels playing', async ({ page }) => {
    await page.addInitScript(() => {
      localStorage.tunedChannels = JSON.stringify({ 939: [205, 209] });
    });
    await openScanner(page);
    const remove = page.getByRole('button', { name: 'Remove SPD East from my channels' });
    await expect(remove).toBeInViewport({ ratio: 0.95 });
    await remove.click();
    await expect(page.locator('.channel')).toHaveCount(1);
    await expect(page.locator('.channel')).toContainText('SPD North');
    await expect.poll(() => output(page)).toEqual(['live']);
  });
});

test('browser back from Recordings restores the live waveform without reconnecting', async ({ page }) => {
  await openScanner(page);
  await page.evaluate(() => ((window as any).radio.level = 1));
  await event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 205 });
  const trace = page.locator('.waveform path');
  await expect(trace).toHaveAttribute('d', fullPeak);
  await expect(trace).toHaveAttribute('fill', 'none');
  const original = await trace.elementHandle();
  await page.evaluate(() => ((window as any).radio.level = 0));
  await page.getByRole('button', { name: 'Recordings', exact: true }).tap();
  await expect(page.locator('.compact .waveform')).toBeVisible();
  expect(await trace.evaluate((el, old) => el === old, original)).toBe(true);
  await expect(trace).toHaveAttribute('d', fullPeak);
  await page.evaluate(() => ((window as any).radio.level = 1));
  await page.locator('.record').first().tap();
  await expect.poll(() => output(page)).toEqual(['clip']);
  await page.goBack();
  await expect(page.locator('.deck:not(.compact)')).toBeVisible();
  expect(await trace.evaluate((el, old) => el === old, original)).toBe(true);
  await expect(trace).toHaveAttribute('d', fullPeak);
  await expect.poll(() => output(page)).toEqual(['live']);
  await page.goForward();
  await expect(page.locator('.record').first()).toBeVisible();
  await page.goBack();
  await expect(trace).toHaveAttribute('d', fullPeak);
  expect(await page.evaluate(() => (window as any).radio.connections)).toBe(1);
  await page.getByRole('button', { name: 'Pause', exact: true }).tap();
  await page.locator('.channel .title').first().tap();
  await page.locator('.record').first().tap();
  await page.goBack();
  await expect(page.locator('.deck .status')).toHaveText('Paused');
  await expect(page.locator('.waveform')).toBeVisible();
  await expect.poll(() => output(page)).toEqual([]);
});

test('one Pause control silences live output but pauses recordings at their position', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 700 });
  await openScanner(page);
  const live = page.locator('audio').first();
  const tap = (name: string) => page.getByRole('button', { name, exact: true }).tap();
  await expect(page.getByRole('button', { name: /^(Un)?mute$/i })).toHaveCount(0);
  await tap('Pause');
  await expect(live).toHaveJSProperty('muted', true);
  await expect(live).toHaveJSProperty('paused', false);
  await page.evaluate(() => ((window as any).radio.level = 1));
  await event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 205 });
  await expect(page.locator('.waveform path')).toHaveAttribute('d', fullPeak);
  await tap('Play');
  await expect(live).toHaveJSProperty('muted', false);
  await expect.poll(() => output(page)).toEqual(['live']);
  await page.locator('.times button').first().tap();
  await expect.poll(() => output(page)).toEqual(['clip']);
  await tap('Pause');
  await expect(page.locator('audio').last()).toHaveJSProperty('paused', true);
  await tap('Play');
  await expect.poll(() => output(page)).toEqual(['clip']);
  await tap('Go live');
  await expect.poll(() => output(page)).toEqual(['live']);
});

test('activity ages advance without another packet and survive the live window', async ({ page }) => {
  const start = Date.now();
  await page.clock.setFixedTime(start);
  await openScanner(page);
  const east = { system_id: 939, tgid: 209, last_seen_ms: 80, ts: new Date(start).toISOString() };
  const packet = { type: 'activity', activity: { 939: { 209: east } } };
  await event(page, packet);
  const row = page.getByRole('button', { name: 'Tune to SPD East, Seattle Police' });
  await expect(row).toContainText('Now');
  await page.clock.setFixedTime(start + 2000);
  await expect(row).toContainText('2s ago');
  await event(page, packet);
  await expect(row).toContainText('2s ago');
  await page.clock.setFixedTime(start + 6000);
  await expect(row).toHaveCount(0);
  await event(page, { type: 'activity', activity: {} });
  await page.getByRole('button', { name: 'Channels', exact: true }).tap();
  await page.getByRole('searchbox').fill('SPD East');
  await expect(page.locator('.tune')).toContainText('6s ago');
  await page.clock.setFixedTime(start + 11000);
  await expect(page.locator('.tune')).toContainText('11s ago');
});

test('Live catches a missed recording without waiting for a transcript or a reload', async ({ page }) => {
  await page.clock.install();
  await openScanner(page);
  const latest = { file_url: '/new', timestamp: new Date().toISOString(), length_ms: 4000 };
  await page.route('**/recordings/s939c205', route => route.fulfill({ json: { 939: { 205: [latest] } } }));
  await page.clock.fastForward(16000);
  await expect(page.locator('.times button')).toHaveCount(2);
  await page.locator('.times button').first().tap();
  await expect(page.locator('audio').nth(1)).toHaveAttribute('src', '/new');
});

test('live channel and speaker follow the forwarded audio during overlapping calls', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.tunedChannels = JSON.stringify({ 939: [205, 209] });
  });
  await openScanner(page);
  const send = (active_tgid: number, active_source_id?: number) => event(page, {
    type: 'activity', active_system_id: 939, active_tgid, active_source_id,
    activity: { 939: {
      205: { system_id: 939, tgid: 205, source_id: 42, last_seen_ms: 20 },
      209: { system_id: 939, tgid: 209, source_id: 88, last_seen_ms: 30 },
    } },
  });
  const speaker = page.locator('.deck .speakers');
  await send(205, 77);
  await expect(speaker).toHaveText('#77');
  await expect(page.locator('.channel.busy')).toContainText('East');
  await send(209, 99);
  await expect(page.locator('.channel.speaking')).toContainText('East');
  await expect(page.locator('.deck h1')).toContainText('East');
  await expect(speaker).toHaveText('#99');
  await send(209, 42);
  await expect(speaker).toHaveText('North Dispatch');
  await send(209, 0);
  await expect(speaker).toHaveCount(0);
  await send(209);
  await expect(speaker).toHaveText('#88');
  await event(page, { type: 'activity', activity: {} });
  await expect(speaker).toHaveCount(0);
  await expect(page.locator('.channel.speaking')).toHaveCount(0);
});

test('a simultaneous call stays visible while delayed timestamps advance and expires on duplicates', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.tunedChannels = JSON.stringify({ 939: [205, 209] });
  });
  await openScanner(page);
  const update = (ts: string, last_seen_ms: number) => event(page, {
    type: 'activity', active_system_id: 939, active_tgid: 205,
    activity: { 939: { 209: { system_id: 939, tgid: 209, ts, last_seen_ms } } },
  });
  const label = page.locator('.deck .concurrent');
  await update('2026-12-24T06:00:01Z', 4300);
  await expect(label).toHaveCount(0);
  await update('2026-12-24T06:00:02Z', 2100);
  await expect(label).toContainText('Also active · SPD East');
  await expect(page.locator('.channel.busy')).toContainText('SPD East');
  await expect(page.locator('.channel.speaking')).toContainText('SPD North');
  expect(await page.locator('.deck').evaluate(el => el.scrollHeight - el.clientHeight)).toBe(0);
  await update('2026-12-24T06:00:02Z', 2600);
  await expect(label).toHaveCount(0, { timeout: 3500 });
  await expect(page.locator('.channel.busy')).toHaveCount(0);
});

test('live audio drives On air and the trace before channel metadata arrives', async ({ page }) => {
  await openScanner(page);
  const status = page.locator('.deck .status');
  await expect(status).toHaveText('Scanning');
  await page.evaluate(() => ((window as any).radio.level = 1));
  await expect(status).toHaveText('On air');
  await expect(page.locator('.waveform path')).toHaveAttribute('d', fullPeak);
  await expect(page.locator('.deck h1')).toHaveText('SPD North');
  await event(page, { type: 'activity', activity: {} });
  await expect(status).toHaveText('On air');
  await page.evaluate(() => ((window as any).radio.level = 0));
  await expect(status).toHaveText('Last heard');
  await expect(status).toHaveText('Scanning', { timeout: 7000 });
});

test('recording waveform follows the clip through pause, seek and return to live', async ({ page }) => {
  await page.addInitScript(() => {
    // Supply decoded sample extrema without a network or codec dependency.
    (window as any).OfflineAudioContext = class {
      async decodeAudioData() {
        (window as any).decodeCount = ((window as any).decodeCount ?? 0) + 1;
        return { getChannelData: () => Float32Array.of(0.25, -1, 0, 0) };
      }
    };
  });
  await openScanner(page);
  let requests = 0;
  page.on('request', request => {
    if (request.url().endsWith('/initial') && request.resourceType() === 'fetch') requests++;
  });
  await page.locator('.times button').first().tap();
  const wave = page.locator('.recording-wave');
  await expect(wave.locator('path').first()).toHaveAttribute('d', / 13 .* 46 /);
  await page.getByRole('button', { name: 'Pause', exact: true }).tap();
  const media = page.locator('audio').last();
  await media.evaluate((el: HTMLAudioElement) => {
    Object.defineProperty(el, 'readyState', { value: 4 });
  });
  await wave.getByRole('slider').fill('1');
  await expect(media).toHaveJSProperty('currentTime', 1);
  expect(requests).toBe(1);
  await page.getByRole('button', { name: 'Go live' }).tap();
  await expect(wave).toHaveCount(0);
  await expect(page.locator('.waveform')).toHaveCSS('opacity', '1');
  await page.locator('.times button').first().tap();
  await expect.poll(() => output(page)).toEqual(['clip']);
  await expect(wave.locator('path').first()).toHaveAttribute('d', / 13 .* 46 /);
  expect(await page.evaluate(() => (window as any).decodeCount)).toBe(1);
});

test('legacy tuner updates speakers mid-call without rolling back on a delayed packet', async ({ page }) => {
  await openScanner(page);
  const send = (source_id: number, second: number) => event(page, {
    type: 'activity', active_system_id: 939, active_tgid: 205,
    activity: { 939: { 205: { system_id: 939, tgid: 205, source_id,
      ts: new Date(second * 1000).toISOString(), last_seen_ms: 1350 } } },
  });
  const badge = page.locator('.deck .speakers');
  await send(77, 1);
  await expect(badge).toHaveText('#77');
  await send(42, 3);
  await expect(badge).toHaveText('North Dispatch');
  await send(77, 2);
  await expect(badge).toHaveText('North Dispatch');
  await send(88, 4);
  await expect(badge).toHaveText('#88');
});

test('each active channel tracks its own radio while the tuner stays on another call', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.tunedChannels = JSON.stringify({ 939: [205, 209] });
  });
  await openScanner(page);
  const packet = (source_id: number) => event(page, {
    type: 'activity', active_system_id: 939, active_tgid: 205,
    activity: { 939: {
      205: { system_id: 939, tgid: 205, source_id: 42, last_seen_ms: 40 },
      209: { system_id: 939, tgid: 209, source_id, ts: '2026-12-24T07:13:22Z', last_seen_ms: 500 },
    } },
  });
  await packet(77);
  await expect(page.locator('.busy .radio')).toHaveText('#77');
  await packet(88);
  await expect(page.locator('.busy .radio')).toHaveText('#88');
  await expect(page.locator('.speaking .radio')).toHaveText('North Dispatch');
  await expect(page.locator('.deck .speakers')).toHaveText('North Dispatch');
});

test('unidentified audio returns to scanning while the trace scrolls away', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.tunedChannels = JSON.stringify({ 939: [205, 209] });
  });
  await openScanner(page);
  const deck = page.locator('.deck');
  const status = deck.locator('.status');
  const trace = deck.locator('.waveform path');
  await page.evaluate(() => ((window as any).radio.level = 1));
  await expect(status).toHaveText('On air');
  await expect(trace).toHaveAttribute('d', fullPeak);
  await expect(deck).not.toContainText('Waiting for channel ID');
  await expect(deck.locator('h1')).toHaveCount(0);
  // No more samples arrive, even a final zero.
  await page.evaluate(() => delete (window as any).radio.level);
  await expect(status).toHaveText('Scanning', { timeout: 1500 });
  await expect(trace).toHaveAttribute('d', fullPeak);
  await expect(deck).not.toContainText('Waiting for channel ID');
  await event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 209, active_source_id: 88 });
  await expect(deck.locator('h1')).toHaveText('SPD East');
  await expect(deck.locator('.speakers')).toHaveText('#88');
  await event(page, { type: 'activity', activity: {} });
  await expect(status).toHaveText('Last heard');
  await expect(status).toHaveText('Scanning', { timeout: 5500 });
  await expect(trace).toHaveAttribute('d', '');
});

test('new audio takes precedence over Last heard before the next channel ID arrives', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.tunedChannels = JSON.stringify({ 939: [205, 209] });
  });
  await openScanner(page);
  const status = page.locator('.deck .status');
  const voice = (level: number) => page.evaluate(v => ((window as any).radio.level = v), level);
  await event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 205, active_source_id: 77 });
  await voice(1);
  await expect(page.locator('.waveform path')).toHaveAttribute('d', fullPeak);
  await event(page, { type: 'activity', activity: {} });
  await voice(0);
  await expect(status).toHaveText('Last heard');
  await expect(page.locator('.deck h1')).toHaveText('SPD North');
  await voice(1);
  await expect(status).toHaveText('On air');
  await expect(page.locator('.deck h1')).toHaveCount(0);
  await expect(page.locator('.deck .speakers')).toHaveCount(0);
  await page.getByRole('button', { name: 'Recordings', exact: true }).tap();
  await expect(page.locator('.compact .status')).toHaveText('On air');
  await event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 209 });
  await expect(page.locator('.compact .status')).toHaveText('SPD East');
});

test('late tuner metadata keeps the speaker with the trace without guessing during overlap', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.tunedChannels = JSON.stringify({ 939: [205, 209] });
  });
  await openScanner(page);
  const north = { system_id: 939, tgid: 205, source_id: 77, last_seen_ms: 12 };
  const east = { ...north, tgid: 209, source_id: 88 };
  const title = page.locator('.deck h1');
  const speaker = page.locator('.deck .speakers');
  await page.evaluate(() => ((window as any).radio.level = 1));
  await event(page, { type: 'activity', activity: { 939: { 205: north, 209: east } } });
  await expect(page.locator('.waveform path')).toHaveAttribute('d', fullPeak);
  await expect(title).toHaveCount(0);
  await expect(speaker).toHaveCount(0);
  await event(page, { type: 'activity', activity: { 939: { 205: north } } });
  await expect(title).toHaveText('SPD North');
  await expect(speaker).toHaveText('#77');
  await event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 209, active_source_id: 88 });
  await expect(title).toHaveText('SPD East');
  await expect(speaker).toHaveText('#88');
  await page.evaluate(() => ((window as any).radio.level = 0));
  await event(page, { type: 'activity', activity: {} });
  await expect(page.locator('.deck .status')).toHaveText('Last heard');
  await expect(title).toHaveText('SPD East');
  await expect(speaker).toHaveText('#88');
  await expect(title).toHaveCount(0, { timeout: 7000 });
  await expect(speaker).toHaveCount(0);
});

for (const exit of ['browser back', 'Live tab', 'Go live', 'clip end']) {
  test(`returning via ${exit} restores a short call heard while browsing recordings`, async ({ page }) => {
    await page.addInitScript(() => {
      localStorage.tunedChannels = JSON.stringify({ 939: [205, 209] });
    });
    await openScanner(page);
    await page.getByRole('button', { name: 'Recordings', exact: true }).tap();
    await page.locator('.record').first().tap();
    await expect.poll(() => output(page)).toEqual(['clip']);
    const live = page.locator('audio').first();
    await expect(live).toHaveJSProperty('muted', true);
    await expect(live).toHaveJSProperty('paused', false);
    // The control channel can deliver both messages before audio comes out of the jitter buffer.
    await event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 209, active_source_id: 88 });
    await event(page, { type: 'activity', activity: {} });
    await page.evaluate(() => ((window as any).radio.level = 1));
    const hiddenTrace = page.locator('.compact .waveform path');
    await expect(hiddenTrace).toHaveCount(1);
    await expect(hiddenTrace).toHaveAttribute('d', '');
    await expect(hiddenTrace).not.toHaveAttribute('transform', /translate/);
    if (exit === 'browser back') await page.goBack();
    else {
      if (exit === 'clip end') await page.evaluate(() => (window as any).radio.finish());
      if (exit === 'Go live') await page.getByRole('button', { name: 'Go live' }).tap();
      if (exit !== 'Live tab') await expect.poll(() => output(page)).toEqual(['live']);
      await page.getByRole('button', { name: 'Live', exact: true }).tap();
    }
    await expect.poll(() => output(page)).toEqual(['live']);
    await expect(page.locator('.deck .waveform')).toHaveCSS('opacity', '1');
    await expect(page.locator('.deck h1')).toHaveText('SPD East');
    await expect(page.locator('.deck .speakers')).toHaveText('#88');
    await expect(page.locator('.deck .waveform path')).toHaveAttribute('d', fullPeak);
    await event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 205, active_source_id: 42 });
    await expect(page.locator('.deck h1')).toHaveText('SPD North');
    await expect(page.locator('.deck .speakers')).toHaveText('North Dispatch');
    // A frozen trace would still contain the pre-return peak.
    await page.evaluate(() => ((window as any).radio.level = 0.01));
    await expect(page.locator('.deck .waveform path')).toHaveAttribute('d', / 18C.* 30$/);
  });
}

test('a stalled handshake tries TURN once, then goes back to normal ICE', async ({ page }) => {
  await page.clock.install();
  await openScanner(page);
  const attempts = () => page.evaluate(() => (window as any).radio.connections);
  await expect.poll(attempts).toBe(1);
  await page.evaluate(() => {
    const radio = (window as any).radio;
    radio.stalls = 2;
    radio.disconnect();
  });
  for (const [index, policy] of ['all', 'relay', 'all'].entries()) {
    if (index > 0) await page.clock.fastForward(16000);
    await page.clock.fastForward(1100);
    await expect.poll(attempts).toBe(index + 2);
    expect(await page.evaluate(() => (window as any).radio.transport)).toBe(policy);
  }
  await expect.poll(() => output(page)).toEqual(['live']);
});

test('a long-lived tab refreshes expired TURN credentials on ICE failure', async ({ page }) => {
  let fetched = 0;
  page.on('request', req => { if (new URL(req.url()).pathname === '/ice-servers') fetched++; });
  const now = Date.now();
  await page.clock.setFixedTime(now);
  await openScanner(page);
  await page.clock.setFixedTime(now + 86400000);
  await page.evaluate(() => (window as any).radio.failIce());
  await expect.poll(() => page.evaluate(() => (window as any).radio.connections)).toBe(2);
  expect(fetched).toBe(2);
  expect(await page.evaluate(() => (window as any).radio.transport)).toBe('relay');
});

test('auto-connect recovers once if the audio track opens without activity updates', async ({ page }) => {
  await openScanner(page);
  const connections = () => page.evaluate(() => (window as any).radio.connections);
  await expect.poll(connections, { timeout: 12500 }).toBe(2);
  expect(await page.evaluate(() => (window as any).radio.transport)).toBe('relay');
  await event(page, { type: 'activity', active_system_id: 939, active_tgid: 205, active_source_id: 77, activity: {} });
  await expect(page.locator('.deck h1')).toHaveText('SPD North');
  await expect(page.locator('.deck .speakers')).toHaveText('#77');
  await expect.poll(() => output(page)).toEqual(['live']);
});

test('bulk activity cannot overwrite newer channel and radio updates on the tuning stream', async ({ page }) => {
  await openScanner(page);
  const send = (id: number) => page.evaluate((id) => (window as any).radio.identity({
    type: 'now_playing', active_system_id: id ? 939 : 0, active_tgid: id ? 205 : 0, active_source_id: id,
  }), id);
  await send(77);
  const badge = page.locator('.deck .speakers');
  await expect(badge).toHaveText('#77');
  await send(42);
  await event(page, { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 205, active_source_id: 77 });
  await expect(badge).toHaveText('North Dispatch');
  await event(page, { type: 'activity', activity: {} });
  await expect(page.locator('.deck h1')).toHaveText('SPD North');
  await send(0);
  await expect(badge).toHaveCount(0);
});

test('a rejected basemap falls back to street tiles and keeps the radio zones', async ({ page }) => {
  await openScanner(page);
  const errors: string[] = [];
  page.on('pageerror', error => errors.push(error.message));
  let rejected = 0;
  await page.route('https://*.basemaps.cartocdn.com/**', route => {
    rejected++;
    return route.fulfill({ status: 403, body: 'Forbidden' });
  });
  await page.route('https://tile.openstreetmap.org/**', route => route.fulfill({
    contentType: 'image/svg+xml',
    body: '<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256"/>',
  }));
  await page.getByRole('button', { name: 'Fire map', exact: true }).tap();
  await expect(page.locator('.leaflet-tile-loaded').first()).toHaveAttribute('src', /tile\.openstreetmap\.org/);
  expect(rejected).toBeGreaterThan(0);
  expect(errors).toEqual([]);
  await expect(page.locator('.leaflet-control-attribution')).not.toContainText('CARTO');
  await expect(page.locator('.leaflet-overlay-pane path').first()).toBeVisible();
});

test('map layers, tune links and incident details work while listening', async ({ page }) => {
  await openScanner(page);
  await page.getByRole('button', { name: 'Fire map', exact: true }).tap();
  const zone = page.locator('.leaflet-overlay-pane path').first();
  await zone.tap();
  await expect(page.locator('.zone-tune-link')).toHaveText('Dispatch North');
  await page.locator('.leaflet-popup-close-button').tap();
  await expect(page.locator('.leaflet-popup')).toHaveCount(0);
  const incident = {
    datetime: new Date().toISOString(), type: 'Medic', address: 'First St', units: ['E1'],
    latitude: 47.63, longitude: -122.35,
  };
  await event(page, { type: 'incidents_updated', incidents: [
    { ...incident, incident_id: '1', active: true },
    { ...incident, incident_id: '2', active: false, longitude: -122.32 },
  ] });
  await expect(page.locator('.incident-marker')).toHaveCount(2);
  await expect(page.locator('.incident-marker.ended path')).toHaveCSS('fill', 'rgb(165, 175, 184)');
  const markers = page.locator('.incident-marker.current');
  await expect(markers.locator('path')).toHaveCSS('fill', 'rgb(183, 230, 255)');
  await expect(markers).toHaveCount(1);
  await expect(markers.locator('svg')).toHaveCSS('width', '28px');
  await expect(markers.locator('path')).toHaveAttribute('paint-order', 'stroke');
  await markers.first().tap();
  await expect(page.locator('.incident-popup')).toContainText('First St');
  await page.locator('.leaflet-popup-close-button').tap();
  await page.getByLabel('Map layers').tap();
  await expect(page.getByLabel('Ended incidents')).toBeChecked();
  await page.getByLabel('Ended incidents').uncheck();
  await expect(page.locator('.incident-marker')).toHaveCount(1);
  await expect(markers).toHaveCount(1);
  await page.getByLabel('Ended incidents').check();
  await expect(page.locator('.incident-marker')).toHaveCount(2);
  await page.getByLabel('Radio zones').uncheck();
  await expect(zone).toHaveCount(0);
  await page.getByLabel('Radio zones').check();
  await expect(zone).toBeAttached();
  await page.keyboard.press('Escape');
  await expect(page.getByLabel('Ended incidents')).toBeHidden();
  await page.getByRole('button', { name: 'Zoom in' }).tap();
  await page.getByRole('button', { name: 'Recenter map' }).tap();
  expect(await output(page)).toEqual(['live']);
});

test('speech clarity remembers the choice and processes only the audible source', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as any;
    const routes = new Set<string>();
    w.routes = () => [...routes];
    function source(name: string) {
      return {
        connect(node: unknown) {
          routes.add(node === w.speaker ? 'bypass' : name);
        },
        disconnect() {
          routes.delete(name);
          routes.delete('bypass');
        },
      };
    }
    function node() {
      return { connect(next: unknown) { return next; } };
    }
    w.AudioContext = class {
      state = 'running';
      destination = w.speaker = {};
      createMediaStreamSource() { return source('live'); }
      createMediaElementSource() { return source('replay'); }
      createBiquadFilter() { return { ...node(), frequency: {}, Q: {}, gain: {} }; }
      createGain() { return { ...node(), gain: {} }; }
      createDynamicsCompressor() {
        return { ...node(), threshold: {}, ratio: {}, knee: {}, attack: {}, release: {} };
      }
      async close() {}
    };
  });
  await openScanner(page);
  const routes = () => page.evaluate(() => (window as any).routes());
  const menu = page.getByRole('button', { name: 'NoraSector menu' });
  const check = page.getByRole('checkbox', { name: 'Speech clarity' });
  const close = page.getByRole('button', { name: 'Close', exact: true });
  await menu.tap();
  await expect(check).not.toBeChecked();
  await check.tap();
  await close.tap();
  expect(await routes()).toEqual(['live']);
  expect(await output(page)).toEqual([]); // no second copy through the native speaker
  await page.getByRole('button', { name: 'Pause', exact: true }).tap();
  expect(await routes()).toEqual([]);
  await page.getByRole('button', { name: 'Play', exact: true }).tap();
  expect(await routes()).toEqual(['live']);
  await page.locator('.times button').first().tap();
  await expect.poll(routes).toEqual(['replay']);
  await menu.tap();
  await check.tap();
  expect(await routes()).toEqual(['bypass']);
  await check.tap();
  await close.tap();
  await page.getByRole('button', { name: 'Go live' }).tap();
  expect(await routes()).toEqual(['live']);
  await page.reload();
  await expect.poll(routes).toEqual(['live']);
  await menu.tap();
  await expect(check).toBeChecked();
  await check.tap();
  expect(await output(page)).toEqual(['live']);
});

test('speech clarity falls back to native playback without Web Audio', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('norasector:speech-clarity', '1');
    (window as any).AudioContext = undefined;
  });
  await openScanner(page);
  expect(await output(page)).toEqual(['live']);
  await page.locator('.times button').first().tap();
  await expect.poll(() => output(page)).toEqual(['clip']);
  await page.getByRole('button', { name: 'Go live' }).tap();
  expect(await output(page)).toEqual(['live']);
});
