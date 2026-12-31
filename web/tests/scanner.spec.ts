import { test, expect, type Page } from '@playwright/test';

// Only the network, clock-independent radio events and platform media signals
// are simulated. Exercise the real Svelte tree, controller and data handlers.
async function openScanner(page: Page, blocked = false, preload = false, patches: () => object = () => []) {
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
          if (tune.type !== 'tune_tgids') {
            w.radio.command = tune;
            return;
          }
          w.radio.tune = tune;
          w.radio.priority = tune.priority;
          const reply = { ...tune, type: 'channels_tuned' };
          if (w.tuneReplies) w.tuneReplies.push(reply);
          else w.radio.event(reply);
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
    else if (u.pathname === '/activity/last-seen') json = [
      { system_id: 939, tgid: 205, last_seen_ms: 30000 },
      { system_id: 939, tgid: 209, last_seen_ms: 150 * 3600000 },
    ];
    else if (u.pathname === '/api/patches') json = patches();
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
          name: 'Regional Radio (PSERN)',
          departments: {
            'Seattle Police': {
              channels: [
                { name: 'Dispatch North', tgid: 205 },
                { name: 'Dispatch East', tgid: 209 },
              ],
            },
          },
        },
        {
          id: 2508,
          name: 'County Radio',
          departments: {
            'Transit Police': {
              channels: [
                { name: 'Transit Police Primary', tgid: 209 },
                { name: 'Transit Dispatch', tgid: 205 },
                { name: 'Airport Operations', tgid: 301 },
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

test('growing box rewinds a concurrent call, survives upload and goes live without retuning', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('tunedChannels', JSON.stringify({939:[205,209]})));
  await openScanner(page);
  const start = Date.now() - 4300;
  const call = {system_id:939, tgid:209, id:'east', start_ms:start, duration_ms:4300, live:true};
  const north = { ...call, tgid: 205, id: 'north', start_ms: start + 400, duration_ms: 3900 };
  const msg = (playing: object | null, request=1) => event(page, {
    type:'now_playing',active_system_id:939,active_tgid:205,
    replay:{request,calls:[north,call],playing}
  });
  const command = () => page.evaluate(() => (window as any).radio.command);
  await msg(null,0);
  const rows = page.locator('.channel .title > span');
  const order = ['SPD North ›', 'SPD East ›'];
  await expect(rows).toHaveText(order);
  const box = page.getByRole('button',{name:/Replay SPD East from the beginning/});
  await expect(box).toHaveText('0:04');
  const original = await box.elementHandle();
  const bounds = await box.boundingBox();
  await box.tap();
  expect(await command()).toEqual({type:'replay_live',channel:{system_id:939,tgid:209},id:'east',request:1});
  await msg(null,0);
  await expect(page.locator('.deck h1')).toHaveText('SPD East');
  await expect(page.locator('.deck')).toContainText('Rewinding…');
  await expect(page.locator('.channel.speaking')).toHaveCount(0);
  await expect(page.locator('.channel.rewinding')).toContainText('SPD East');
  call.duration_ms=6500;
  await msg({...call,position_ms:2200,paused:false});
  await expect(box).toHaveText('0:02');
  await expect(page.locator('.deck')).toContainText('0:02 / 0:06');
  await expect(page.locator('.deck')).toContainText('Live now · SPD North');
  await page.getByRole('button',{name:'Pause',exact:true}).tap();
  expect(await command()).toEqual({type:'pause_replay',paused:true});
  await expect.poll(() => output(page)).toEqual([]);
  await page.getByRole('button',{name:'Play',exact:true}).tap();
  expect(await command()).toEqual({type:'pause_replay',paused:false});
  call.live=false;
  await msg({...call,position_ms:3800,paused:false});
  await expect(box).toHaveAccessibleName(/saving$/);
  await event(page,{type:'recordings_updated',system_id:939,tgid:209,recordings:[
    {timestamp:new Date(start-110).toISOString(),file_url:'/new',length_ms:6500},
  ]});
  await expect(box).toHaveAccessibleName(/saved$/);
  await expect(rows).toHaveText(order);
  await expect(page.getByRole('button',{name:/SPD East recording/})).toHaveCount(0);
  expect(await box.evaluate((el, before) => el === before, original)).toBe(true);
  expect(await box.boundingBox()).toEqual(bounds);
  await expect(page.locator('.deck h1')).toHaveText('SPD East');
  await page.getByRole('button',{name:'Go live',exact:true}).tap();
  expect(await command()).toEqual({type:'go_live'});
  await msg(null);
  await expect(rows).toHaveText(order);
  await expect(box).toHaveCount(0);
  await expect(page.getByRole('button',{name:/SPD East recording/})).toHaveCount(1);
  await expect(page.locator('.deck h1')).toHaveText('SPD North');
  expect(await output(page)).toEqual(['live']);
});

test('an uploaded replay keeps the focused button and plays the saved file immediately', async ({ page }) => {
  await openScanner(page);
  const channel = { system_id: 939, tgid: 205 };
  const call = { ...channel, id: 'north', start_ms: Date.now() - 9500, duration_ms: 9000, live: false };
  const report = (calls: object[]) => event(page, {
    type: 'now_playing', replay: { request: 0, calls, playing: null },
  });
  await report([call]);
  const button = page.locator('.times button').first();
  await expect(button).toHaveAccessibleName(/saving$/);
  await button.focus();
  const original = await button.elementHandle();
  const recording = { timestamp: new Date(call.start_ms - 110).toISOString(), file_url: '/new', length_ms: 9000 };
  await event(page, { type: 'recordings_updated', ...channel, recordings: [recording] });
  await expect(button).toHaveAccessibleName(/SPD North recording/);
  await expect(button).toBeFocused();
  await button.press('Enter');
  await expect(page.locator('audio').nth(1)).toHaveAttribute('src', '/new');
  await report([]);
  await event(page, { type: 'recordings_updated', ...channel, recordings: [recording] });
  expect(await button.evaluate((el, before) => el === before, original)).toBe(true);
  await expect(page.locator('.times button')).toHaveCount(2);
  await expect(button.locator('.timer')).toHaveCount(0);
});

test('name sorting includes the pin alphabetically and latest activity puts it first', async ({ page }) => {
  await page.addInitScript(() => localStorage.tunedChannels = JSON.stringify({ 939: [205, 209], 2508: [205] }));
  await openScanner(page);
  const sort = page.getByRole('combobox', { name: 'Sort channels by' });
  const rows = page.locator('.channel .title > span');
  const north = 'SPD North ›', east = 'SPD East ›', transit = 'Transit Dispatch ›';
  await expect(sort).toHaveValue('latest');
  await expect(rows).toHaveText([north, east, transit]);
  await sort.selectOption({ label: 'Name' });
  await expect(rows).toHaveText([east, north, transit]);
  await page.reload({ waitUntil: 'domcontentloaded' });
  await expect(sort).toHaveValue('name');
  await expect(rows).toHaveText([east, north, transit]);
  await expect(page.locator('.times button').first()).toBeVisible();
  const call = { system_id: 2508, tgid: 205, id: 'transit', start_ms: Date.now(), duration_ms: 950, live: true };
  await event(page, { type: 'now_playing', replay: { request: 0, calls: [call], playing: null } });
  await expect(page.locator('.growing')).toHaveAccessibleName(/Transit Dispatch/);
  await expect(rows).toHaveText([east, north, transit]);
  const pin = page.locator('.channel').getByRole('button', { name: /Pin SPD North/ });
  await pin.tap();
  await expect(pin).toHaveAttribute('aria-pressed', 'true');
  await expect(rows).toHaveText([east, north, transit]);
  await sort.selectOption({ label: 'Latest transmission' });
  await expect(rows).toHaveText([north, transit, east]);
  await sort.selectOption({ label: 'Name' });
  await expect(rows).toHaveText([east, north, transit]);
  expect(await page.evaluate(() => (window as any).radio.priority)).toEqual({ system_id: 939, tgid: 205 });
});

test('rewind stays level when an empty row above fills and older files load', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.tunedChannels = JSON.stringify({ 939: [205, 209] });
    localStorage['norasector:pin'] = '939:209';
  });
  await openScanner(page);
  const north = { system_id: 939, tgid: 205, id: 'north', start_ms: Date.now() - 3200, duration_ms: 3200, live: true };
  await event(page, { type: 'now_playing', active_system_id: 939, active_tgid: 205,
    replay: { request: 0, calls: [north], playing: null } });
  const rows = page.locator('.channel');
  await expect(rows.first()).toContainText('No recent recordings');
  const box = rows.nth(1).locator('.growing');
  const top = () => box.evaluate(el => el.getBoundingClientRect().top);
  const y = await top();
  await box.tap();
  const recordings = [1, 2, 3, 4].map(i => ({
    timestamp: new Date(Date.now() - i * 60000).toISOString(), file_url: '/older-' + i, length_ms: 4900,
  }));
  await event(page, { type: 'recordings_updated', system_id: 939, tgid: 209, recordings });
  await event(page, { type: 'recordings_updated', system_id: 939, tgid: 205, recordings });
  await expect(rows.first().locator('.times button')).toHaveCount(4);
  await expect(rows.nth(1).locator('.times button')).toHaveCount(5);
  expect(await top()).toBe(y);
  expect(await box.evaluate(el => el.clientWidth / el.parentElement!.clientWidth)).toBeLessThan(0.45);
});

test('a new call moves the channel up during replay and a late upload leaves it there', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('tunedChannels', JSON.stringify({ 939: [205, 209] })));
  await openScanner(page);
  const start = Date.now() - 4300;
  const east = { system_id: 939, tgid: 209, id: 'east', start_ms: start, duration_ms: 4300, live: true };
  const north = { ...east, tgid: 205, id: 'north', start_ms: start + 500 };
  const next = { ...east, id: 'next', start_ms: Date.now(), duration_ms: 240 };
  const msg = (request: number, calls: object[], playing: object | null) => event(page, {
    type: 'now_playing', active_system_id: 939, active_tgid: 205, replay: { request, calls, playing },
  });
  await msg(0, [north, east], null);
  const rows = page.locator('.channel .title > span');
  const order = ['SPD North ›', 'SPD East ›'];
  await expect(rows).toHaveText(order);
  const buttons = page.locator('.channel').filter({ hasText: 'SPD East' }).locator('.times button');
  await buttons.first().tap();
  await expect(rows).toHaveText(order);
  const original = await buttons.first().elementHandle();
  await msg(1, [north, next], { ...east, live: false, position_ms: 3200, paused: false });
  await expect(rows).toHaveText(['SPD East ›', 'SPD North ›']);
  await expect(buttons).toHaveText(['0:00', '0:03']);
  await expect(buttons.nth(1)).toHaveAttribute('aria-current', 'true');
  expect(await buttons.nth(1).evaluate((el, prior) => el === prior, original)).toBe(true);
  await msg(1, [north, next], null);
  await expect(page.locator('.deck h1')).toHaveText('SPD North');
  await event(page, { type: 'recordings_updated', system_id: 939, tgid: 209, recordings: [
    { timestamp: new Date(start).toISOString(), file_url: '/new', length_ms: east.duration_ms },
  ] });
  await expect(rows).toHaveText(['SPD East ›', 'SPD North ›']);
  await expect(buttons).toHaveCount(2);
  await expect(buttons.first()).toHaveAccessibleName(/Replay SPD East.*live/);
  await expect(buttons.last()).toHaveAccessibleName(/SPD East recording/);
  const nav = page.getByRole('navigation');
  await nav.getByRole('button', { name: 'Recordings' }).tap();
  await nav.getByRole('button', { name: 'Live' }).tap();
  await expect(rows).toHaveText(['SPD East ›', 'SPD North ›']);
});

test('channel order follows call starts across systems, buffer expiry, uploads and pins', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('tunedChannels', JSON.stringify({ 939: [205, 209], 2508: [205] })));
  await openScanner(page);
  const start = Date.now() - 14000;
  const east = { system_id: 939, tgid: 209, id: 'east', start_ms: start, duration_ms: 1600, live: true };
  const transit = { ...east, system_id: 2508, tgid: 205, id: 'transit', start_ms: start + 100 };
  const north = { ...east, tgid: 205, id: 'north', start_ms: start + 6300 };
  const send = (calls: typeof east[], source = 42) => event(page, {
    type: 'now_playing', active_system_id: 939, active_tgid: 209, active_source_id: source,
    replay: { request: 0, calls, playing: null },
  });
  const save = (call: typeof east, skew: number) => event(page, {
    type: 'recordings_updated', system_id: call.system_id, tgid: call.tgid,
    recordings: [{ timestamp: new Date(call.start_ms + skew).toISOString(),
      file_url: '/' + call.id, length_ms: call.duration_ms }],
  });
  const rows = page.locator('.channel .title > span');
  const n = 'SPD North ›', e = 'SPD East ›', t = 'Transit Dispatch ›';
  await expect(rows).toHaveText([n, e, t]);
  await send([east]);
  await expect(rows).toHaveText([e, n, t]);
  await send([transit, east]);
  await expect(rows).toHaveText([t, e, n]);
  await send([{ ...east, duration_ms: 4800 }, { ...transit, live: false }], 77);
  await expect(rows).toHaveText([t, e, n]);
  await send([]);
  await expect(rows).toHaveText([t, e, n]);
  // The recorder clock can put the two saved timestamps in the opposite order.
  await save(transit, -150);
  await save({ ...east, duration_ms: 4800 }, 120);
  await expect(rows).toHaveText([t, e, n]);
  const pinEast = page.locator('.channel').getByRole('button', { name: 'Pin SPD East' });
  await pinEast.tap();
  await send([north]);
  await expect(rows).toHaveText([e, n, t]);
  await pinEast.tap();
  await expect(rows).toHaveText([n, t, e]);
  await send([{ ...north, start_ms: start - 5000, id: 'older' }]);
  await expect(rows).toHaveText([n, t, e]);
  await save({ ...east, start_ms: start + 10000, id: 'missed' }, 0);
  await expect(rows).toHaveText([e, n, t]);
});

test('newer live and saved calls stay ahead of an older replay through out-of-order uploads', async ({ page }) => {
  await openScanner(page);
  const channel = { system_id: 939, tgid: 205 };
  const start = Date.now() - 24000;
  const original = { ...channel, id: 'original', start_ms: start, duration_ms: 7500, live: true };
  const next = { ...channel, id: 'next', start_ms: start + 12000, duration_ms: 2800, live: true };
  const playing = { ...original, live: false, position_ms: 4300, paused: false };
  const send = (calls: object[], request = 1) => event(page, {
    type: 'now_playing', active_system_id: 939, active_tgid: 205,
    replay: { request, calls, playing: request ? playing : null },
  });
  const upload = (call: typeof original) => event(page, {
    type: 'recordings_updated', ...channel,
    recordings: [{ timestamp: new Date(call.start_ms - 100).toISOString(),
      file_url: '/' + call.id, length_ms: call.duration_ms }],
  });
  await send([original], 0);
  const buttons = page.locator('.times button');
  await buttons.first().tap();
  const control = await buttons.first().elementHandle();
  await send([next]);
  await expect(buttons.first()).toHaveAccessibleName(/Replay SPD North.*live/);
  await expect(buttons.nth(1)).toHaveAttribute('aria-current', 'true');
  await send([{ ...next, live: false }]);
  await expect(buttons.first()).toHaveAccessibleName(/saving$/);
  await upload(next);
  await expect(buttons).toHaveCount(3);
  await expect(buttons.first()).toHaveAccessibleName(/SPD North recording/);
  await expect(buttons.nth(1)).toHaveText('0:04');
  await send([]);
  await upload({ ...next, id: 'newest', start_ms: start + 21000 });
  await upload(original);
  await expect(buttons).toHaveCount(4);
  await expect(buttons.nth(2)).toHaveAccessibleName(/saved$/);
  await expect(buttons.nth(2)).toHaveAttribute('aria-current', 'true');
  await expect(buttons.nth(2)).toHaveText('0:04');
  expect(await buttons.nth(2).evaluate((el, prior) => el === prior, control)).toBe(true);
  await expect(page.locator('.deck')).toContainText('0:04 / 0:07');
  await send([{ ...next, id: 'live', start_ms: Date.now() }]);
  await expect(buttons).toHaveCount(5);
  await expect(buttons.first()).toHaveAccessibleName(/live$/);
  await expect(buttons.nth(3)).toHaveAttribute('aria-current', 'true');
  await buttons.first().tap();
  expect(await page.evaluate(() => (window as any).radio.command.id)).toBe('live');
});

test('rewind restores a paused scanner, ignores stale acknowledgments and yields to file playback', async ({page}) => {
  await openScanner(page);
  const call={id:'north',system_id:939,tgid:205,start_ms:Date.now(),duration_ms:720,live:true};
  const msg=(request:number,playing:object|null)=>event(page,{type:'now_playing',active_tgid:205,
    active_system_id:939,replay:{request,calls:[call],playing}});
  await msg(0,null);
  await page.getByRole('button',{name:'Pause',exact:true}).tap();
  const box=page.locator('.times .growing');
  await box.tap();
  await expect.poll(()=>output(page)).toEqual(['live']);
  await box.tap();
  await msg(1,null);
  await expect(page.locator('.deck')).toContainText('Rewinding…');
  await msg(2,null);
  await expect.poll(()=>output(page)).toEqual([]);
  await box.tap();
  await page.getByRole('button',{name:/SPD North recording/}).first().tap();
  expect(await page.evaluate(()=>(window as any).radio.command)).toEqual({type:'go_live'});
  await expect.poll(()=>output(page)).toEqual(['clip']);
  await msg(3,{...call,paused:false,position_ms:500});
  await expect(page.locator('.deck')).toContainText('Earlier call');
});

test('live replay progress moves between tuner updates, freezes on pause and resets on restart', async ({ page }) => {
  const now = Date.now();
  await page.clock.install({ time: now });
  await openScanner(page);
  await page.clock.pauseAt(now + 3000);
  const call = { id: 'north', system_id: 939, tgid: 205, start_ms: now, duration_ms: 4000, live: true };
  const report = (position_ms: number, paused = false) => event(page, {
    type: 'now_playing', active_system_id: 939, active_tgid: 205,
    replay: { request: 1, calls: [call], playing: { ...call, position_ms, paused } },
  });
  await event(page, { type: 'now_playing', replay: { request: 0, calls: [call], playing: null } });
  const button = page.locator('.times .growing');
  const progress = () => button.locator('.played').evaluate(el => new DOMMatrix(getComputedStyle(el).transform).a);
  await button.dispatchEvent('click');
  await page.clock.runFor(150);
  expect(await progress()).toBe(0);
  await report(800);
  await page.clock.runFor(320);
  const mid = await progress();
  await page.clock.runFor(160);
  const later = await progress();
  expect(later).toBeGreaterThan(mid + 0.015);
  expect(later).toBeCloseTo(1280 / 4480, 2);
  call.duration_ms = 4560;
  await report(1280);
  expect(await progress()).toBeCloseTo(later, 2);
  await page.clock.runFor(200);
  expect(await progress()).toBeGreaterThan(later);
  await page.getByRole('button', { name: 'Pause', exact: true }).dispatchEvent('click');
  const paused = await progress();
  await page.clock.runFor(400);
  expect(await progress()).toBe(paused);
  await report(1480, true);
  await page.clock.runFor(500);
  await page.getByRole('button', { name: 'Play', exact: true }).dispatchEvent('click');
  call.live = false;
  await report(1480);
  await page.clock.runFor(350);
  expect(await progress()).toBeCloseTo(1830 / 4560, 2);
  await page.clock.runFor(1200);
  const stale = await progress();
  await page.clock.runFor(500);
  expect(await progress()).toBe(stale);
  expect(stale).toBeLessThan(0.6);
  await button.dispatchEvent('click');
  expect(await progress()).toBe(0);
  await report(3000);
  expect(await progress()).toBe(0);
  await event(page, { type: 'now_playing', replay: { request: 2, calls: [call],
    playing: { ...call, position_ms: call.duration_ms, paused: false } } });
  await page.clock.runFor(350);
  expect(await progress()).toBe(1);
  await page.getByRole('button', { name: 'Go live', exact: true }).dispatchEvent('click');
  await expect(page.locator('.times .played')).toHaveCount(0);
});

test('reduced motion keeps live replay progress on the reported position', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await openScanner(page);
  const call = { id: 'north', system_id: 939, tgid: 205, start_ms: Date.now(), duration_ms: 4000, live: true };
  await event(page, { type: 'now_playing', replay: { request: 0, calls: [call], playing: null } });
  await page.locator('.times .growing').tap();
  await event(page, { type: 'now_playing', replay: { request: 1, calls: [call],
    playing: { ...call, position_ms: 1000, paused: false } } });
  const positions = await page.locator('.times .played').evaluate(async el => {
    const frames: number[] = [];
    for (let n = 0; n < 8; n++) {
      await new Promise(requestAnimationFrame);
      frames.push(new DOMMatrix(getComputedStyle(el).transform).a);
    }
    return [...new Set(frames)];
  });
  expect(positions).toEqual([0.25]);
});

test('desktop Blotter opens after a deploy without requesting an obsolete panel script', async ({ page }) => {
  await page.setViewportSize({ width: 1366, height: 768 });
  await openScanner(page);
  await page.route('**/*SummaryPanel*', route => route.fulfill({ contentType: 'text/html', body: '<!doctype html>' }));
  const send = (text: string) => event(page, {
    type: 'summary_updated',
    summaries: [{ system_id: 939, group_name: 'Seattle', summary: text, created_at: new Date().toISOString() }],
  });
  await send('**First report**');
  await page.getByRole('navigation').getByRole('button', { name: 'Blotter' }).click();
  const panel = page.locator('[data-tour="summary-panel"]');
  await expect(panel.locator('strong')).toHaveText('First report');
  await expect(panel.locator('strong')).toBeInViewport();
  await send('**Updated report**');
  await expect(panel.locator('strong')).toHaveText('Updated report');
  await page.getByRole('navigation').getByRole('button', { name: 'Live' }).click();
  await page.getByRole('button', { name: 'NoraSector menu' }).click();
  await page.getByRole('button', { name: 'Blotter · Radio summaries' }).click();
  await expect(panel.locator('strong')).toHaveText('Updated report');
  expect(await output(page)).toEqual(['live']);
});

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
  await expect(page.locator('.deck .status')).toHaveText('Last heard');
  await expect(page.locator('.deck h1')).toHaveText('SPD North');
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
  const about = page.getByRole('dialog', { name: 'About NoraSector' });
  await expect(about).toContainText('open-source radio scanner for Test region');
  await expect(about).toContainText('Turbine');
  await expect(about.getByRole('link', { name: /Get the source/ })).toHaveAttribute('href', 'https://github.com/norasector/norasector-rs');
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

test('Channels hides quiet groups after seven days, remembers the override and restores live traffic', async ({ page }) => {
  const now = Date.now();
  await page.clock.setFixedTime(now);
  await openScanner(page);
  const channels = page.getByRole('button', { name: 'Channels', exact: true });
  await channels.tap();
  const show = page.getByRole('checkbox', { name: /Show channels with no traffic/ });
  const groups = page.locator('.department');
  await expect(show).not.toBeChecked();
  await page.clock.setFixedTime(now + 18 * 3600000);
  await expect(groups).toHaveText([/Seattle Police\s*2/]);
  await page.clock.setFixedTime(now + 18 * 3600000 + 1000);
  await expect(groups).toHaveText([/Seattle Police\s*1/]);
  await page.getByRole('searchbox').fill('Transit Dispatch');
  await expect(groups).toHaveCount(0);
  await expect(page.getByText(/No matching channels had traffic/)).toBeVisible();
  await show.check();
  await expect(page.locator('.tune')).toContainText('No traffic in 7 days');
  await page.reload({ waitUntil: 'domcontentloaded' });
  await channels.tap();
  await expect(show).toBeChecked();
  await expect(groups).toHaveText([/Seattle Police\s*2/, /Transit Police\s*3/]);
  await show.uncheck();
  await expect(groups).toHaveCount(1);
  const transit = { system_id: 2508, tgid: 205, last_seen_ms: 40 };
  await event(page, { type: 'activity', activity: { 2508: { 205: transit } } });
  await expect(groups).toHaveText([/Seattle Police\s*2/, /Transit Police\s*1/]);
  await groups.last().tap();
  await expect(page.locator('.tune')).toContainText('Transit Dispatch');
  expect(await page.evaluate(() => JSON.parse(localStorage.tunedChannels))).toEqual({ 939: [205] });
});

test('Channels distinguishes an empty activity window from an unavailable one', async ({ page }) => {
  await openScanner(page);
  let failed = false;
  await page.route('**/activity/last-seen', route => route.fulfill({ status: failed ? 503 : 200, json: [] }));
  for (failed of [false, true]) {
    await page.reload({ waitUntil: 'domcontentloaded' });
    await page.getByRole('button', { name: 'Channels', exact: true }).tap();
    if (!failed) {
      await expect(page.getByText(/No matching channels had traffic/)).toBeVisible();
      await expect(page.locator('.department')).toHaveCount(0);
    } else {
      await expect(page.locator('.department')).toHaveCount(2);
    }
  }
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

test('priority broadcast identifies its origin, keeps pins and respects pause and replay', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 700 });
  await page.addInitScript(() => { localStorage['norasector:pin'] = '939:205'; });
  await openScanner(page);
  const deck = page.locator('.deck');
  const notice = { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 209,
    active_source_id: 42, priority_broadcast: true };
  await event(page, notice);
  await expect(deck).toContainText('Priority broadcast');
  await expect(deck.locator('h1')).toHaveText('SPD East');
  await expect(deck.locator('[aria-pressed]')).toHaveCount(0);
  expect(await deck.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  const tap = (name: string) => page.getByRole('button', { name, exact: true }).tap();
  await tap('Pause');
  await event(page, { ...notice, active_source_id: 77 });
  await expect(deck).toContainText('Paused');
  await expect(page.locator('audio').first()).toHaveJSProperty('muted', true);
  await tap('Play');
  await page.locator('.times button').first().tap();
  await event(page, notice);
  await expect.poll(() => output(page)).toEqual(['clip']);
  await expect(deck).toContainText('Replay');
  await tap('Go live');
  await event(page, { ...notice, active_tgid: 205, priority_broadcast: false });
  await expect(deck.locator('h1')).toHaveText('SPD North');
  await expect(deck).not.toContainText('Priority broadcast');
  expect(await page.evaluate(() => JSON.parse(localStorage.tunedChannels))).toEqual({ 939: [205] });
  expect(await page.evaluate(() => localStorage['norasector:pin'])).toBe('939:205');
  const clip = { file_url: '/new', timestamp: new Date().toISOString(), length_ms: 4000,
    speakers: [{ src: 42, pos: 0, priority_broadcast: true }] };
  await page.route('**/recordings/s939c209*', route => route.fulfill({ json: { 939: { 209: [clip] } } }));
  await page.getByRole('button', { name: /Last priority broadcast · SPD East/ }).tap();
  await expect(page.locator('.entry .record').first()).toContainText('Priority broadcast');
});

test('last priority broadcast waits for an untuned upload and leaves older alerts alone', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 700 });
  await openScanner(page);
  const at = Date.now();
  const alert = { timestamp: new Date(at - 1500).toISOString(), file_url: '/new', length_ms: 10500,
    speakers: [{ src: 42, pos: 0, priority_broadcast: true }], transcription: 'New dispatch alert' };
  const older = { ...alert, timestamp: new Date(at - 600000).toISOString(),
    transcription: 'Previous dispatch alert', file_url: '/initial' };
  let requests = 0;
  await page.route('**/recordings/s939c209*', route => route.fulfill({
    json: { 939: { 209: ++requests === 1 ? [older] : [alert, older] } },
  }));
  await event(page, { type: 'now_playing', active_system_id: 939, active_tgid: 209, priority_broadcast: true });
  await page.getByRole('button', { name: /Last priority broadcast · SPD East/ }).tap();
  const focus = page.getByRole('region', { name: 'Last priority broadcast' });
  await expect(focus).toContainText('Waiting for the recording');
  await expect(focus).not.toContainText('Previous dispatch alert');
  await expect(focus).toContainText('New dispatch alert', { timeout: 8000 });
  await expect(page.getByText('New dispatch alert')).toHaveCount(1);
  await expect(focus.locator('.record')).toBeInViewport();
  expect(await focus.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  expect(await output(page)).toEqual(['live']);
  await focus.locator('.record').tap();
  await expect.poll(() => output(page)).toEqual(['clip']);
  await expect(page.locator('.player')).toContainText('Replay · SPD East');
  await expect(focus.getByRole('link')).toHaveAttribute('href', '/new');
  await page.getByRole('button', { name: /Play oldest first/ }).tap();
  const replay = page.locator('audio').nth(1);
  await expect(replay).toHaveAttribute('src', '/initial');
  await page.evaluate(() => (window as any).radio.finish());
  await expect(replay).toHaveAttribute('src', '/new');
  await page.evaluate(() => (window as any).radio.finish());
  await expect.poll(() => output(page)).toEqual(['live']);
  await page.getByLabel('Recording channel').selectOption('939:205');
  await expect(focus).toHaveCount(0);
  expect(await page.evaluate(() => JSON.parse(localStorage.tunedChannels))).toEqual({ 939: [205] });
});

test('last priority broadcast finds the heard call beyond the first history page and keeps it on forward', async ({ page }) => {
  await openScanner(page);
  const at = Date.now();
  const notice = { type: 'now_playing', active_system_id: 939, active_tgid: 205, priority_broadcast: true };
  await event(page, notice);
  await event(page, { ...notice, priority_broadcast: false });
  // The shortcut was left on screen while this channel received more calls.
  await page.clock.setFixedTime(at + 3600000);
  const newer = Array.from({ length: 500 }, (_, i) => ({
    timestamp: new Date(at + 3600000 - i * 6000).toISOString(), file_url: '/later-' + i,
    length_ms: 5000, transcription: 'Later call ' + i,
    speakers: [{ src: 42, pos: 0, priority_broadcast: i === 0 }],
  }));
  const heard = { timestamp: new Date(at - 13500).toISOString(), file_url: '/new', length_ms: 22440,
    speakers: [{ src: 7, pos: 0 }, { src: 42, pos: 11.68, priority_broadcast: true }], transcription: 'Heard announcement' };
  await page.route('**/recordings/s939c205*', route => {
    const offset = Number(new URL(route.request().url()).searchParams.get('offset'));
    return route.fulfill({ json: { 939: { 205: offset < 500 ? newer.slice(offset, offset + 250) : [heard] } } });
  });
  await page.getByRole('button', { name: /Last priority broadcast/ }).tap();
  const focus = page.getByRole('region', { name: 'Last priority broadcast' });
  await expect(focus).toContainText('Heard announcement');
  await expect(page.locator('.record').first()).toContainText('Heard announcement');
  await expect(page.locator('.record').nth(1)).toContainText('Later call 0');
  await page.goBack();
  await expect(focus).toHaveCount(0);
  await event(page, notice);
  await page.goForward();
  await expect(focus).toContainText('Heard announcement');
  await page.getByLabel('Time window').selectOption({ label: 'Last 5 min' });
  await expect(focus).toHaveCount(0);
});

test('a missing priority recording has a bounded wait, error feedback and a working retry', async ({ page }) => {
  await openScanner(page);
  const at = Date.now();
  await event(page, { type: 'now_playing', active_system_id: 939, active_tgid: 209, priority_broadcast: true });
  await page.clock.setFixedTime(at + 180000);
  let calls = 0;
  const clip = { file_url: '/new', timestamp: new Date(at - 1500).toISOString(), length_ms: 8000,
    speakers: [{ src: 42, pos: 0, priority_broadcast: true }], transcription: 'Recovered broadcast' };
  await page.route('**/recordings/s939c209*', route => {
    if (++calls === 1) return route.fulfill({ status: 503 });
    return route.fulfill({ json: { 939: { 209: calls === 2 ? [] : [clip] } } });
  });
  await page.getByRole('button', { name: /Last priority broadcast/ }).tap();
  const focus = page.getByRole('region', { name: 'Last priority broadcast' });
  await focus.getByRole('button', { name: /Retry/ }).tap();
  await expect(focus).toContainText('isn’t in recent recordings');
  await focus.getByRole('button', { name: 'Check again' }).tap();
  await expect(focus).toContainText('Recovered broadcast');
  await expect(page.getByText('No recordings found in this window.')).toHaveCount(0);
});

test('a priority shortcut offers only its live replay and picks up the saved clip from the tuner', async ({ page }) => {
  await openScanner(page);
  const now = Date.now();
  const call = { system_id: 939, tgid: 205, id: 'alert', start_ms: now - 500, duration_ms: 500, live: true };
  const notice = { type: 'now_playing', active_system_id: 939, active_tgid: 205, priority_broadcast: true };
  await event(page, { ...notice, replay: { request: 0, calls: [call], playing: null } });
  await page.getByRole('button', { name: /Last priority broadcast/ }).tap();
  const focus = page.getByRole('region', { name: 'Last priority broadcast' });
  await focus.getByRole('button', { name: /Replay from start/ }).tap();
  expect(await page.evaluate(() => (window as any).radio.command)).toMatchObject({ type: 'replay_live', id: 'alert' });
  await event(page, { ...notice, priority_broadcast: false,
    replay: { request: 1, calls: [{ ...call, id: 'other' }], playing: null } });
  await expect(focus).toContainText('Waiting for the recording');
  await event(page, { type: 'recordings_updated', system_id: 939, tgid: 205,
    recordings: [{ file_url: '/new', timestamp: new Date(now - 1700).toISOString(), length_ms: 10000,
      transcription: 'Saved priority audio', speakers: [{ src: 42, pos: 0, priority_broadcast: true }] }] });
  await expect(focus).toContainText('Saved priority audio');
  await expect(page.getByText('Saved priority audio')).toHaveCount(1);
});

test('citywide priority recordings keep their original dispatch channel after the patch ends', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 700 });
  // The open-source site's default audience is empty. Supply the same site
  // configuration as the dispatch fixture without putting it in the app.
  await page.route('**/src/site.json*', route => route.fulfill({
    contentType: 'text/javascript',
    body: 'export default {"citywideDispatch":{"939":[203,205,207,209]}}',
  }));
  await openScanner(page);
  const start = Date.now() - 1200;
  const patch = { origin: 209, members: [203, 205, 207] };
  const recording = (n: number, broadcast_patch?: typeof patch) => ({
    timestamp: new Date(start - n * 5000).toISOString(), length_ms: 14120, file_url: n ? '/old' + n : '/new',
    speakers: [{ src: 77, pos: 0, priority_broadcast: true, broadcast_patch }, { src: 42, pos: 11.76 }],
    transcription: 'Dispatch announcement',
  });
  const copies = [
    recording(0, patch),
    recording(1, { origin: 209, members: [205, 207] }),
    recording(2),
    recording(3, { origin: 999, members: [203, 205, 207, 209] }),
  ];
  await event(page, { type: 'recordings_updated', system_id: 939, tgid: 205, recordings: copies });
  const north = page.locator('.channel').filter({ hasText: 'SPD North' });
  await north.locator('.times button').first().tap();
  const deck = page.locator('.deck');
  await expect(deck.locator('h1')).toHaveText('SPD North');
  await expect(deck).toContainText('Citywide priority broadcast');
  await expect(deck).toContainText('Originated on SPD East');
  await page.getByRole('button', { name: 'Go live' }).tap();
  await north.locator('.title').tap();
  const rows = page.locator('.record');
  await expect(rows.first()).toContainText('SPD North');
  await expect(rows.first()).toContainText('Citywide priority broadcast');
  await expect(rows.first()).toContainText('Originated on SPD East');
  await expect(rows.filter({ hasText: 'Citywide' })).toHaveCount(1);
  for (const row of [rows.nth(1), rows.nth(2), rows.nth(3)]) {
    await expect(row).toContainText('Priority broadcast');
    await expect(row).not.toContainText('Originated on');
  }
  await rows.first().tap();
  await expect(page.locator('.player')).toContainText('Replay · SPD North');
  await expect(rows.first()).toContainText('Originated on SPD East');
  expect(await rows.first().evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  expect(await page.evaluate(() => JSON.parse(localStorage.tunedChannels))).toEqual({ 939: [205] });
});

test('the menu lists every patch once and only tunes a channel on request', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 700 });
  await page.addInitScript(() => { localStorage['norasector:pin'] = '939:205'; });
  await openScanner(page, false, false, () => [
    { system_id: 939, supergroup: 209, members: [205] },
    { system_id: 2508, supergroup: 209, members: [205, 301] },
  ]);
  const entry = page.getByRole('button', { name: 'Active patches' });
  await expect(entry).toHaveCount(0);
  await page.getByRole('button', { name: 'NoraSector menu' }).tap();
  await expect(entry).toContainText('2');
  await entry.tap();
  const panel = page.getByRole('dialog', { name: 'Active patches' });
  await expect(panel.getByRole('region')).toHaveCount(2);
  await expect(panel.getByRole('listitem')).toHaveCount(5);
  const police = panel.getByRole('region', { name: 'Patch on SPD East' });
  await expect(police).toContainText('PSERN · 2 channels');
  await expect(police.getByRole('listitem').filter({ hasText: 'SPD North' })).toContainText('Tuned');
  const transit = panel.getByRole('region', { name: 'Patch on Transit Police Primary' });
  await expect(transit).toContainText('County Radio · 3 channels');
  await expect(transit.getByRole('button')).toHaveCount(3);
  expect(await panel.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  const selections = () => page.evaluate(() => JSON.parse(localStorage.tunedChannels));
  expect(await selections()).toEqual({ 939: [205] });
  expect(await output(page)).toEqual(['live']);
  await transit.getByRole('button', { name: 'Tune to Transit Dispatch' }).tap();
  await expect(transit.getByRole('listitem').filter({ hasText: 'Transit Dispatch' })).toContainText('Tuned');
  await expect.poll(selections).toEqual({ 939: [205], 2508: [205] });
  await expect(police.getByRole('button')).toHaveCount(1);
  expect(await page.evaluate(() => localStorage['norasector:pin'])).toBe('939:205');
  expect(await output(page)).toEqual(['live']);
});

test('air held is visible through silence, ages and clears independently of priority audio', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 710 });
  await page.clock.install();
  const mark = { system_id: 939, tgid: 205, age_ms: 84000, remaining_ms: 16000 };
  const patch = { system_id: 939, supergroup: 209, members: [205] };
  await openScanner(page, false, false, () => ({ patches: [patch], air_held: [mark] }));
  const deck = page.locator('.deck');
  const badge = page.locator('.channel .air-held');
  await expect(deck).toContainText('Scanning');
  await expect(deck).toContainText('SPD North · Air held');
  await expect(badge).toContainText(/Air held · 1:2[45]/);
  await expect(page.locator('.channel .patch')).toContainText('SPD East');
  await page.clock.fastForward(2000);
  await expect(badge).toContainText(/Air held · 1:2[67]/);
  const packet = { type: 'activity', activity: {}, active_system_id: 939, active_tgid: 205 };
  await event(page, packet);
  await expect(deck.locator('h1')).toHaveText('SPD North');
  await expect(deck.locator('.air-held')).toHaveText(/^\s*Air held/);
  expect(await deck.evaluate(el => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight)).toBe(true);
  await event(page, { ...packet, active_tgid: 209, priority_broadcast: true });
  await expect(deck).toContainText('Priority broadcast');
  await expect(deck.locator('h1')).toHaveText('SPD East');
  await expect(deck).toContainText('SPD North · Air held');
  await event(page, { type: 'activity', activity: {} });
  await page.getByRole('button', { name: 'Channels', exact: true }).tap();
  await page.getByRole('searchbox').fill('SPD North');
  await expect(page.locator('.tune .air-held')).toContainText('Air held');
  await page.route('**/api/patches*', route => route.fulfill({ status: 503 }));
  await page.clock.fastForward(4500);
  await expect(page.locator('.air-held')).toHaveCount(0);
  expect(await page.evaluate(() => JSON.parse(localStorage.tunedChannels))).toEqual({ 939: [205] });
  expect(await output(page)).toEqual(['live']);
});

test('air held expires between polls without changing another system or interrupting replay', async ({ page }) => {
  await page.clock.install();
  await page.addInitScript(() => { localStorage.tunedChannels = JSON.stringify({939:[205],2508:[205]}); });
  await openScanner(page, false, false, () => ({
    patches: [], air_held: [{system_id:939,tgid:205,age_ms:30000,remaining_ms:1900}],
  }));
  await expect(page.locator('.channel .air-held')).toHaveCount(1);
  await expect(page.locator('.channel').filter({ hasText: 'Transit Dispatch' })).not.toContainText('Air held');
  await page.locator('.times button').first().tap();
  await expect(page.locator('.deck')).not.toContainText('Air held');
  await page.clock.fastForward(2700);
  await expect(page.locator('.channel .air-held')).toHaveCount(0);
  expect(await output(page)).toEqual(['clip']);
});

test('the patch overview updates during replay and distinguishes an outage from an empty list', async ({ page }) => {
  await page.clock.install();
  await openScanner(page);
  async function nextPoll() {
    // Even a quiet tuner keeps sending activity while the patches API is down.
    await event(page, { type: 'activity', activity: {} });
    await page.clock.fastForward(4500);
  }
  await page.locator('.times button').first().tap();
  await expect.poll(() => output(page)).toEqual(['clip']);
  await page.getByRole('button', { name: 'NoraSector menu' }).tap();
  await page.getByRole('button', { name: 'Active patches' }).tap();
  const panel = page.getByRole('dialog', { name: 'Active patches' });
  await expect(panel).toContainText('No active patches reported');
  await page.route('**/api/patches*', route => route.fulfill({
    json: [{ system_id: 2508, supergroup: 209, members: [205, 301] }],
  }));
  await nextPoll();
  await expect(panel).toContainText('Airport Operations');
  await page.route('**/api/patches*', route => route.fulfill({ status: 503 }));
  await nextPoll();
  await expect(panel).toContainText('Patch status is unavailable');
  await expect(panel.getByRole('listitem')).toHaveCount(0);
  await page.unroute('**/api/patches*');
  await nextPoll();
  await expect(panel).toContainText('No active patches reported');
  await page.keyboard.press('Escape');
  await expect(panel).toHaveCount(0);
  expect(await output(page)).toEqual(['clip']);
  expect(await page.evaluate(() => (window as any).radio.connections)).toBe(1);
});

test('a live patch shows both names without retuning and clears during silence', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 700 });
  await page.clock.install();
  let linked = false;
  await openScanner(page, false, false, () => linked ? [{ system_id: 939, supergroup: 209, members: [205] }] : []);
  const badge = page.locator('.channel .patch');
  await expect(badge).toHaveCount(0);
  linked = true;
  await page.clock.fastForward(5000);
  await expect(badge).toHaveText('Patched with SPD East');
  const activity = { 939: {
    205: { system_id: 939, tgid: 205, source_id: 42, last_seen_ms: 20 },
    209: { system_id: 939, tgid: 209, source_id: 42, last_seen_ms: 20 },
  } };
  await event(page, { type: 'activity', active_system_id: 939, active_tgid: 205, activity });
  await expect(page.locator('.deck h1')).toHaveText('SPD North');
  await expect(page.locator('.deck .patch')).toHaveText('Patched with SPD East');
  await expect(page.getByRole('button', { name: /Tune to SPD East/ })).toHaveCount(0);
  expect(await page.locator('.deck').evaluate(el => el.scrollHeight - el.clientHeight)).toBe(0);
  await event(page, { type: 'activity', activity: {} });
  await page.getByRole('button', { name: 'Channels', exact: true }).tap();
  await page.getByRole('searchbox').fill('SPD East');
  await expect(page.locator('.tune .patch')).toHaveText('Patched with SPD North');
  linked = false;
  await page.clock.fastForward(5000);
  await expect(page.locator('.patch')).toHaveCount(0);
  expect(await page.evaluate(() => JSON.parse(localStorage.tunedChannels))).toEqual({ 939: [205] });
  expect(await output(page)).toEqual(['live']);
});

test('a patch heard on two tuned channels counts once and stale status is discarded', async ({ page }) => {
  await page.clock.install();
  await page.addInitScript(() => { localStorage.tunedChannels = JSON.stringify({ 939: [205, 209] }); });
  await openScanner(page, false, false, () => [{ system_id: 939, supergroup: 209, members: [205] }]);
  await expect(page.locator('.channel .patch')).toHaveCount(2);
  const packet = { type: 'activity', active_system_id: 939, active_tgid: 209, activity: { 939: {
    205: { system_id: 939, tgid: 205, source_id: 42, last_seen_ms: 20 },
    209: { system_id: 939, tgid: 209, source_id: 42, last_seen_ms: 20 },
  } } };
  await event(page, packet);
  await expect(page.locator('.deck .patch')).toHaveText('Patched with SPD North');
  await expect(page.locator('.deck .concurrent, .channel.busy')).toHaveCount(0);
  // A member can still receive a separate call while the link is announced.
  packet.activity[939][205].source_id = 88;
  await event(page, packet);
  await expect(page.locator('.deck .concurrent')).toHaveText('Also active · SPD North');
  packet.activity[939][205].source_id = 42;
  await event(page, packet);
  await expect(page.locator('.deck .concurrent')).toHaveCount(0);
  await page.route('**/api/patches*', route => route.fulfill({ status: 503 }));
  await page.clock.fastForward(5000);
  await expect(page.locator('.patch')).toHaveCount(0);
  await event(page, packet);
  await expect(page.locator('.deck .concurrent')).toHaveText('Also active · SPD North');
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
  await expect(speaker).toHaveText('#88');
  await expect(page.locator('.deck .status')).toHaveText('Last heard');
  await expect(page.locator('.channel.speaking')).toHaveCount(0);
});

test('last speaker stays through short gaps and expires three seconds after the latest call', async ({ page }) => {
  const now = Date.now();
  await page.clock.install({ time: now });
  await page.addInitScript(() => localStorage.setItem('tunedChannels', JSON.stringify({ 939: [205, 209] })));
  await openScanner(page);
  await page.clock.pauseAt(now + 3000);
  const send = (tgid = 0, source = 0) => event(page, {
    type: 'now_playing', active_system_id: tgid ? 939 : 0, active_tgid: tgid, active_source_id: source,
  });
  const status = page.locator('.deck .status');
  const title = page.locator('.deck h1');
  const badge = page.locator('.deck .speakers button');
  const row = page.locator('.channel .radio');
  const subtitle = page.locator('.player .details small');
  await send(205, 42);
  await expect(badge).toHaveText('North Dispatch');
  const original = await badge.elementHandle();
  await send();
  await page.clock.runFor(750);
  await expect(status).toHaveText('Last heard');
  await expect(title).toHaveText('SPD North');
  await expect(subtitle).toHaveText('SPD North · Last heard');
  await expect(row).toHaveText('North Dispatch');
  expect(await badge.evaluate((node, prior) => node === prior, original)).toBe(true);
  await expect(page.locator('.channel.speaking')).toHaveCount(0);
  await send(209, 88);
  await expect(status).toHaveText('On air');
  await expect(title).toHaveText('SPD East');
  await expect(subtitle).toHaveText('SPD East');
  await expect(badge).toHaveText('#88');
  await expect(row).toHaveText('#88');
  await page.clock.runFor(200);
  await send();
  await page.clock.runFor(2200);
  await send(); // Idle reports must not restart the timeout.
  await page.clock.runFor(799);
  await expect(status).toHaveText('Last heard');
  await expect(badge).toHaveText('#88');
  await expect(row).toHaveText('#88');
  await page.clock.runFor(1);
  await expect(status).toHaveText('Scanning');
  await expect(subtitle).toHaveText(/^Scanning/);
  await expect(title).toHaveCount(0);
  await expect(row).toHaveCount(0);
  await expect(badge).toHaveCount(0);
});

test('last speaker stays on a single channel when the audio outlasts its ID', async ({ page }) => {
  await openScanner(page);
  await event(page, { type: 'now_playing', active_system_id: 939, active_tgid: 205, active_source_id: 77 });
  await page.evaluate(() => ((window as any).radio.level = 1));
  await expect(page.locator('.waveform path')).toHaveAttribute('d', fullPeak);
  await event(page, { type: 'now_playing', active_tgid: 0 });
  await expect(page.locator('.deck .speakers')).toHaveText('#77');
  await page.evaluate(() => ((window as any).radio.level = 0));
  await expect(page.locator('.deck .status')).toHaveText('Last heard');
  await expect(page.locator('.deck .speakers')).toHaveText('#77');
  await expect(page.locator('.channel .radio')).toHaveText('#77');
  await event(page, { type: 'now_playing', active_system_id: 939, active_tgid: 205, active_source_id: 0 });
  await expect(page.locator('.deck .status')).toHaveText('On air');
  await expect(page.locator('.deck .speakers')).toHaveCount(0);
  await expect(page.locator('.channel .radio')).toHaveCount(0);
});

test('a busy channel cannot replace the last speaker during the end of another call', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('tunedChannels', JSON.stringify({ 939: [205, 209] })));
  await openScanner(page);
  await event(page, { type: 'now_playing', active_system_id: 939, active_tgid: 205, active_source_id: 77 });
  await page.evaluate(() => ((window as any).radio.level = 1));
  await expect(page.locator('.waveform path')).toHaveAttribute('d', fullPeak);
  await event(page, { type: 'activity', activity: { 939: {
    209: { system_id: 939, tgid: 209, source_id: 88, last_seen_ms: 30 },
  } } });
  await expect(page.locator('.busy .radio')).toHaveText('#88');
  await event(page, { type: 'now_playing', active_tgid: 0 });
  await page.evaluate(() => ((window as any).radio.level = 0));
  await expect(page.locator('.deck .status')).toHaveText('Last heard');
  await expect(page.locator('.deck h1')).toHaveText('SPD North', { timeout: 800 });
  await expect(page.locator('.deck .speakers')).toHaveText('#77');
  await expect(page.locator('.player .details small')).toHaveText('SPD North · Last heard');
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
  await expect(page.locator('.deck .status')).toHaveText('Last heard');
  await expect(badge).toHaveText('North Dispatch');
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

test('aircraft markers use two silhouettes and follow heading updates', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await openScanner(page);
  await page.getByRole('button', { name: 'Fire map', exact: true }).tap();
  const flights = [
    { hex: 'AA0001', type: 'helicopter', lon: -122.41, track: 0 },
    { hex: 'AA0002', type: 'fixed_wing', lon: -122.35, track: 45 },
    { hex: 'AA0003', type: 'medevac', lon: -122.29, track: 180 },
  ].map(ac => ({ ...ac, lat: 47.63, updated_at: Date.now() }));
  await event(page, { type: 'aircraft_updated', aircraft: flights });
  const [heli, plane, medevac] = flights.map(ac => page.locator(`[title="${ac.hex}"] .aircraft-marker`));
  const body = await heli.locator('path').first().getAttribute('d');
  await expect(plane.locator('path').first()).not.toHaveAttribute('d', body!);
  await expect(medevac.locator('path').first()).toHaveAttribute('d', body!);
  await expect(medevac).toHaveCSS('fill', 'rgb(255, 152, 141)');
  await expect(plane).toHaveAttribute('style', /rotate\(45deg\)/);
  flights[1].track = 90;
  await event(page, { type: 'aircraft_updated', aircraft: flights });
  await expect(plane).toHaveAttribute('style', /rotate\(90deg\)/);
  await plane.tap();
  await expect(page.locator('.incident-popup')).toContainText('Fixed Wing');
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

async function mockAudioGraph(page: Page) {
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
      sampleRate = 48000;
      destination = w.speaker = {};
      createMediaStreamSource() { return source('live'); }
      createMediaElementSource() { return source('replay'); }
      createWaveShaper() { return node(); }
      createIIRFilter() {
        w.detectors = (w.detectors ?? 0) + 1;
        return node();
      }
      createBiquadFilter() { return { ...node(), frequency: {}, Q: {}, gain: {} }; }
      createGain() {
        const gain = {
          value: 1,
          setTargetAtTime(value: number) { this.value = value; },
          setValueAtTime(value: number) { this.value = value; },
        };
        (w.gains ??= []).push(gain);
        w.outputGain ??= gain;
        return { ...node(), gain, disconnect() {} };
      }
      createDynamicsCompressor() {
        return { ...node(), threshold: {}, ratio: {}, knee: {}, attack: {}, release: {} };
      }
      async close() {}
    };
  });
}

test('handoff fades only the old voice, waits for the latest request and returns to native audio', async ({ page }) => {
  await mockAudioGraph(page);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.addInitScript(() => {
    localStorage.setItem('tunedChannels', JSON.stringify({ 939: [205, 209] }));
    localStorage.setItem('norasector:volume', '85');
  });
  await openScanner(page);
  const east = { system_id: 939, tgid: 209, id: 'east', start_ms: Date.now(), duration_ms: 2250, live: true };
  const north = { ...east, id: 'north', tgid: 205 };
  const msg = (request: number, playing: object | null) => event(page, {
    type: 'now_playing', active_system_id: 939, active_tgid: 205,
    replay: { request, calls: [north, east], playing },
  });
  const graph = () => page.evaluate(() => {
    const w = window as any;
    return [...w.gains.map((node: GainNode['gain']) => node.value), ...w.routes()];
  });
  await msg(0, null);
  await page.getByRole('button', { name: /Replay SPD North/ }).tap();
  await page.getByRole('button', { name: /Replay SPD East/ }).tap();
  await msg(1, { ...north, position_ms: 400, paused: false });
  expect(await graph()).toEqual([0.85, 0.04, 'live']);
  await msg(2, { ...east, position_ms: 200, paused: false });
  expect(await graph()).toEqual([0.85, 1, 'live']);
  await expect(page.locator('.deck h1')).toHaveText('SPD East');
  await page.getByRole('button', { name: 'Volume', exact: true }).tap();
  const slider = page.getByRole('slider', { name: 'Volume' });
  await slider.fill('100');
  await slider.press('Escape');
  await page.getByRole('button', { name: 'Go live', exact: true }).tap();
  await msg(2, { ...east, position_ms: 800, paused: false });
  expect(await graph()).toEqual([1, 0.04, 'live']);
  await msg(2, null);
  await expect.poll(() => output(page)).toEqual(['live']);
  expect(await graph()).toEqual([1, 1]);
});

test('volume boosts live and replay once, survives reload and resets to native playback', async ({ page }) => {
  await mockAudioGraph(page);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await openScanner(page);
  const button = page.getByRole('button', { name: 'Volume', exact: true });
  const slider = page.getByRole('slider', { name: 'Volume' });
  const graph = () => page.evaluate(() => [(window as any).outputGain?.value, ...(window as any).routes()]);
  await button.tap();
  await expect(slider).toHaveValue('100');
  await slider.fill('175');
  expect(await graph()).toEqual([expect.closeTo(2.45), 'live']);
  expect(await page.evaluate(() => (window as any).detectors)).toBe(1);
  expect(await output(page)).toEqual([]);
  await slider.fill('250');
  expect(await graph()).toEqual([expect.closeTo(4.33), 'live']);
  await slider.press('Escape');
  await expect(slider).toBeHidden();
  await expect(button).toBeFocused();
  await page.getByRole('button', { name: 'NoraSector menu' }).tap();
  await page.getByRole('checkbox', { name: 'Speech clarity' }).tap();
  await page.getByRole('button', { name: 'Close', exact: true }).tap();
  expect(await graph()).toEqual([expect.closeTo(4.33), 'live']);
  await page.locator('.times button').first().tap();
  await expect.poll(graph).toEqual([expect.closeTo(4.33), 'replay']);
  await button.tap();
  await slider.fill('50');
  expect(await graph()).toEqual([0.5, 'replay']);
  await expect(page.locator('audio').last()).toHaveJSProperty('volume', 1);
  await slider.fill('300');
  await page.getByRole('button', { name: 'Go live' }).tap();
  await expect(slider).toBeHidden();
  expect(await graph()).toEqual([expect.closeTo(5.8), 'live']);
  expect(await page.evaluate(() => (window as any).detectors)).toBe(1);
  await page.reload();
  await expect.poll(graph).toEqual([expect.closeTo(5.8), 'live']);
  await button.tap();
  await expect(slider).toHaveValue('300');
  await page.getByRole('button', { name: 'Reset volume to 100%' }).tap();
  await expect(slider).toHaveValue('100');
  expect(await graph()).toEqual([1, 'live']); // Clarity still enabled.
  await page.getByRole('button', { name: 'NoraSector menu' }).tap();
  await page.getByRole('checkbox', { name: 'Speech clarity' }).tap();
  expect(await output(page)).toEqual(['live']);
});

test('volume mute leaves playback running and native fallback reports unavailable boost', async ({ page }) => {
  await page.addInitScript(() => { (window as any).AudioContext = undefined; });
  await page.setViewportSize({ width: 320, height: 670 });
  await openScanner(page);
  const button = page.getByRole('button', { name: 'Volume', exact: true });
  const slider = page.getByRole('slider', { name: 'Volume' });
  await button.tap();
  await slider.fill('200');
  await expect(page.getByText('Boost unavailable for this audio.')).toBeVisible();
  await slider.fill('0');
  await expect(slider).toHaveAttribute('aria-valuetext', 'Muted');
  expect(await output(page)).toEqual([]);
  await expect(page.locator('audio').first()).toHaveJSProperty('paused', false);
  await page.locator('.times button').first().tap();
  await expect(page.locator('audio').last()).toHaveJSProperty('paused', false);
  expect(await output(page)).toEqual([]);
  await button.tap();
  await slider.fill('50');
  await expect(page.locator('audio').last()).toHaveJSProperty('volume', 0.5);
  expect(await output(page)).toEqual(['clip']);
  await page.getByRole('button', { name: 'Go live' }).tap();
  await expect(page.locator('audio').first()).toHaveJSProperty('volume', 0.5);
  expect(await output(page)).toEqual(['live']);
});

test('volume preserves a saved boost on upgrade and reset clears it', async ({ page }) => {
  await mockAudioGraph(page);
  await page.addInitScript(() => {
    if (!sessionStorage.getItem('seeded')) {
      localStorage.setItem('norasector:volume', '300');
      sessionStorage.setItem('seeded', '1');
    }
  });
  await openScanner(page);
  const button = page.getByRole('button', { name: 'Volume', exact: true });
  const slider = page.getByRole('slider', { name: 'Volume' });
  await button.tap();
  await expect(slider).toHaveValue('200');
  expect(await page.evaluate(() => (window as any).outputGain.value)).toBeCloseTo(3.03);
  await page.getByRole('button', { name: 'Reset volume to 100%' }).tap();
  await page.reload();
  await button.tap();
  await expect(slider).toHaveValue('100');
});

test('volume lifts speech between loud peaks without clipping or ducking the next syllable', async ({ page }) => {
  await openScanner(page);
  const levels = await page.evaluate(async () => {
    const { playbackVolume } = await import('/src/lib/webrtc/volume.ts');
    const result = [];
    for (const level of [50, 100, 150, 200, 300]) {
      const context = new OfflineAudioContext(1, 24000, 48000);
      const signal = context.createConstantSource();
      signal.offset.value = 0.05;
      signal.offset.setValueAtTime(0.9, 0.2);
      signal.offset.setValueAtTime(-0.9, 0.24);
      signal.offset.setValueAtTime(0.05, 0.25);
      signal.connect(playbackVolume(context, level).input);
      signal.start();
      const samples = (await context.startRendering()).getChannelData(0);
      result.push({
        before: samples[4800], after: samples[12480],
        max: Math.max(...samples), min: Math.min(...samples),
      });
    }
    return result;
  });
  for (const [i, {before, after, max, min}] of levels.entries()) {
    expect(before).toBeCloseTo([0.025, 0.05, 0.096, 0.152, 0.29][i], 3);
    expect(after).toBeCloseTo(before, 4);
    expect(max).toBeLessThan(1);
    expect(min).toBeCloseTo(-max, 4);
    if (i >= 2) expect(max).toBeGreaterThan(0.9);
  }
});

test('live volume lifts soft voices, releases after a tone and leaves noise and strong speech alone', async ({ page }) => {
  await openScanner(page);
  const results = await page.evaluate(async () => {
    const { liveLeveler, playbackVolume } = await import('/src/lib/webrtc/volume.ts');
    const results = [];
    for (const rate of [44100, 48000]) {
      for (const volume of [100, 200, 300]) {
        const ctx = new OfflineAudioContext(1, rate * 3, rate);
        const leveler = liveLeveler(ctx, playbackVolume(ctx, volume).input);
        leveler.setLevel(volume);
        const source = ctx.createConstantSource();
        for (const [i, amplitude] of [0.0007, 0.01, 0.08, 0.9, 0.01, 0.0007].entries())
          source.offset.setValueAtTime(amplitude, i / 2);
        source.connect(leveler.input);
        source.start();
        const audio = (await ctx.startRendering()).getChannelData(0);
        const at = (s: number) => audio[Math.round(rate * s)];
        results.push({
          volume, quiet: at(0.95), strong: at(1.45), recovered: at(2.25),
          noise: at(0.45), tail: at(2.95), peak: audio.reduce((m, x) => Math.max(m, Math.abs(x)), 0),
        });
      }
    }
    return results;
  });
  for (const {volume, quiet, strong, recovered, noise, tail, peak} of results) {
    const boost = (volume / 100) ** 1.6;
    expect(quiet).toBeCloseTo(volume === 300 ? 0.182 : volume === 200 ? 0.063 : 0.01, 3);
    expect(strong).toBeCloseTo(0.08 * boost, 3);
    expect(recovered).toBeGreaterThan(quiet * 0.94);
    expect(noise).toBeCloseTo(0.0007 * boost, 4);
    expect(tail).toBeCloseTo(noise, 4);
    expect(peak).toBeLessThan(0.98);
  }
});

test('a late initial tune cannot undo a new priority pin when changing channel hold', async ({ page }) => {
  await page.addInitScript(() => { (window as any).tuneReplies = []; });
  await openScanner(page);
  const pin = page.locator('.channel').getByRole('button', { name: /Pin SPD North/ });
  const acknowledge = () => page.evaluate(() => {
    const w = window as any;
    w.radio.event(w.tuneReplies.shift());
  });
  await pin.tap();
  await acknowledge();
  await expect(pin).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('button', { name: 'NoraSector menu' }).tap();
  await page.getByRole('combobox', { name: 'Channel hold' }).selectOption('1500');
  await acknowledge();
  await acknowledge();
  expect(await page.evaluate(() => (window as any).radio.tune)).toMatchObject({
    priority: { system_id: 939, tgid: 205 }, hold_ms: 1500,
  });
  await expect(pin).toHaveAttribute('aria-pressed', 'true');
  expect(await page.evaluate(() => localStorage.getItem('norasector:pin'))).toBe('939:205');
});

test('channel hold updates the current tune and persists without changing the priority', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.tunedChannels = JSON.stringify({ 939: [205, 209] });
    localStorage['norasector:pin'] = '939:209';
  });
  await openScanner(page);
  const menu = page.getByRole('button', { name: 'NoraSector menu' });
  const hold = page.getByRole('combobox', { name: 'Channel hold' });
  const tune = () => page.evaluate(() => (window as any).radio.tune);
  await menu.tap();
  await expect(hold).toHaveValue('1000');
  await expect(hold.locator('option')).toHaveText(['0.3 s', '0.5 s', '1 s', '1.5 s', '2 s']);
  const initial = await tune();
  expect(initial).toMatchObject({ hold_ms: 1000, priority: { system_id: 939, tgid: 209 }, live_replay: true });
  await hold.selectOption('2000');
  expect(await tune()).toEqual({ ...initial, hold_ms: 2000 });
  expect(await page.evaluate(() => (window as any).radio.connections)).toBe(1);
  await page.reload({ waitUntil: 'domcontentloaded' });
  await menu.tap();
  await expect(hold).toHaveValue('2000');
  await expect.poll(tune).toEqual({ ...initial, hold_ms: 2000 });
  await hold.selectOption('300');
  expect(await tune()).toEqual({ ...initial, hold_ms: 300 });
});

test('speech clarity remembers the choice and processes only the audible source', async ({ page }) => {
  await mockAudioGraph(page);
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
