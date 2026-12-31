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
  // Only one of two real peers rewinds. Begin while the UDP sender is
  // still active and verify that only this peer gets the opening twice.
  const inbound = page => page.evaluate(async () =>
    [...(await window.peer.getStats()).values()].find(s=>s.type==='inbound-rtp').packetsReceived);
  await pause(1350);
  const initialCounts = await Promise.all(peers.map(inbound));
  const pulse = async (count, channel = tgid) => {
    for (let i = 0; i < count; i++) {
      const bytes = [8,...varint(system),16,...varint(channel),24,77,32,...varint(20000),
        48,i,58,3,0xf8,0xff,0xfe];
      udp.send(Buffer.from([bytes.length,0,...bytes]),port,'127.0.0.1');
      await pause(20);
    }
  };
  await pulse(38);
  const first = peers[0];
  await first.locator('.times .growing:not(.saving)').first().click({timeout:3000});
  await pulse(35);
  await first.waitForFunction(() => window.messages.some(m =>
    m.replay?.playing?.live && m.replay.playing.position_ms >= 100 &&
    m.replay.playing.duration_ms > m.replay.playing.position_ms + 300), null, {timeout:3000});
  await first.getByRole('button',{name:'Go live',exact:true}).waitFor({state:'hidden',timeout:5000});
  const deltas=(await Promise.all(peers.map(inbound))).map((n,i)=>n-initialCounts[i]);
  console.log('Mid-call replay vs ordinary live packet counts',deltas);
  assert(deltas[0] >= 95 && deltas[1] >= 68 && deltas[1] <= 75);
  // Two listeners hearing the same call choose different reply windows.
  // Only the shorter hold should switch to a competing channel at 600 ms.
  const other = region.presets[0].tgids[system][1];
  if (other) {
    const fast = peers[1];
    await fast.getByRole('button', {name:'NoraSector menu'}).click();
    await fast.getByRole('combobox', {name:'Channel hold'}).selectOption('300');
    await fast.getByRole('button', {name:'Close', exact:true}).click();
    const heardOther = () => Promise.all(peers.map(page => page.evaluate(tg =>
      window.messages.some(m => m.type === 'now_playing' && m.active_tgid === tg), other)));
    await pulse(10);
    await pause(580);
    await pulse(6, other);
    await pause(120);
    assert.deepEqual(await heardOther(), [false, true]);
    await pause(350);
    await pulse(6, other);
    await pause(120);
    assert.deepEqual(await heardOther(), [true, true]);
    console.log('Independent channel holds verified');
  }
  if (process.env.PRIORITY_DISPATCH) {
    async function tune(page, channels) {
      await page.evaluate(tgids => {
        window.messages.length = 0;
        window.dial.send(JSON.stringify({type:'tune_tgids',tgids:{42:tgids},priority:{system_id:42,tgid:102}}));
      },channels);
      await page.waitForFunction(() => window.messages.some(m => m.type==='channels_tuned'));
    }
    const packets = page => page.evaluate(async () =>
      [...(await window.peer.getStats()).values()].find(s=>s.type==='inbound-rtp').packetsReceived);
    const counts = () => Promise.all(peers.map(packets));
    const broadcast = async () => {
      for (let i=0; i<30; i++) {
        for (const tg of [101,102]) {
          // Make the untuned origin win even across different Redis shards.
          if (i===0 && tg===102) await pause(60);
          const ts = [8,...varint(Math.floor(Date.now()/1000))];
          const bytes = [8,42,16,tg,24,77,32,...varint(20000),42,ts.length,...ts,
            48,i,58,3,0xf8,0xff,0xfe,64,1];
          udp.send(Buffer.from([bytes.length,0,...bytes]),port,'127.0.0.1');
        }
        await pause(20);
      }
      await pause(650);
    };
    await Promise.all([tune(peers[0],[102]),tune(peers[1],[101,102])]);
    const before = await counts();
    await broadcast();
    const after = await counts();
    for (const [i,page] of peers.entries()) {
      const sources = await page.evaluate(() => [...new Set(window.messages
        .filter(m => m.type==='now_playing' && m.priority_broadcast).map(m => m.active_tgid))]);
      const received = after[i]-before[i];
      console.log('priority',i,'packets',received,'origins',sources);
      assert(received>=25 && received<=30);
      assert.deepEqual(sources,[101]);
    }
    await tune(peers[0],[103]);
    await broadcast();
    assert.equal(await packets(peers[0]),after[0]);
    assert(await peers[0].evaluate(() => !window.messages.some(m=>m.priority_broadcast)));
  }
} finally {
  await browser.close();
  try { udp.close(); } catch {}
}
