// Run against a disposable local Compose stack. No radio or outside services.
import { chromium } from 'playwright';
import { strict as assert } from 'node:assert';
import dgram from 'node:dgram';
import { setTimeout as pause } from 'node:timers/promises';
const base = 'http://127.0.0.1:' + (process.env.HTTP_PORT || '18090');
const port = Number(process.env.AUDIO_PORT || 18642);
const udp = dgram.createSocket('udp4');
const browser = await chromium.launch();
try {
  const {region, systems} = await (await fetch(base + '/api/region')).json();
  const system = systems[0];
  const tgid = region.presets[0].tgids[system][0];
  const peers = await Promise.all([0,1].map(async index => {
    const page = await browser.newPage();
    await page.route('**/*', route => route.request().url().startsWith(base)
      ? route.continue() : route.abort());
    await page.addInitScript(() => {
      window.messages = [];
      const observe = dc => dc.addEventListener('message', e => {
        const message = JSON.parse(e.data);
        window.messages.push(message);
      });
      window.RTCPeerConnection = class extends RTCPeerConnection {
        constructor(config) {
          super(config);
          window.peer = this;
          this.addEventListener('datachannel', e => observe(e.channel));
        }
        createDataChannel(...args) {
          window.dial = super.createDataChannel(...args);
          observe(window.dial);
          return window.dial;
        }
      };
    });
    page.on('pageerror', error => console.error(error.message));
    page.on('response', async res => {
      if (res.url().endsWith('/sdp')) console.log('SDP', index, res.status(), (await res.text()).match(/a=candidate:[^\\]*/g));
      else if (res.status()>=400) console.log('HTTP', res.status(), res.url());
    });
    await page.goto(base);
    await page.getByText('Start listening').click({timeout:10000});
    await page.waitForFunction(() => window.messages.some(m => m.type==='channels_tuned'), null, {timeout:18000});
    if (region.layers[system]) await page.locator('.leaflet-overlay-pane path').first().waitFor({state:'attached',timeout:5000});
    return page;
  }));

  function varint(n) {
    const bytes = [];
    while (n >= 128) { bytes.push(n % 128 + 128); n = Math.floor(n / 128); }
    return [...bytes,n];
  }
  // Opus silence fixture. No audio is played by the test.
  for (let i=0; i<30; i++) {
    const ts = [8, ...varint(Math.floor(Date.now()/1000))];
    const bytes = [8,...varint(system),16,...varint(tgid),24,i<15?77:0,32,...varint(20000),
      42,ts.length,...ts,48,i,58,3,0xf8,0xff,0xfe];
    udp.send(Buffer.from([bytes.length,0,...bytes]),port,'127.0.0.1');
    await pause(20);
  }
  await pause(950);
  for (const page of peers) {
    const data = await page.evaluate(async () => {
      const stats = [...(await window.peer.getStats()).values()];
      return {
        packets: stats.find(s=>s.type==='inbound-rtp')?.packetsReceived,
        live: window.messages.filter(m=>m.type==='now_playing').map(m=>[m.active_tgid,m.active_source_id]),
        activity: window.messages.some(m=>m.activity && Object.keys(m.activity).length>0),
        shapes: document.querySelectorAll('.leaflet-overlay-pane path').length,
      };
    });
    console.log(data);
    assert(data.packets >= 25);
    assert(data.live.some(([t,s])=>t===tgid && s===77));
    assert(data.live.some(([t,s])=>t===tgid && s===0));
    assert.deepEqual(data.live.at(-1), [0,0]);
    assert(data.activity);
  }
} finally {
  await browser.close();
  try { udp.close(); } catch {}
}
