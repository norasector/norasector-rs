// Run from the repository root. Uses disposable services and synthetic Opus silence.
import { strict as assert } from 'node:assert';
import { execFileSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import dgram from 'node:dgram';
import { setTimeout as pause } from 'node:timers/promises';
import { chromium } from 'playwright';

const project = 'tuner-test-' + randomUUID();
function compose(...args) {
  return execFileSync('docker', ['compose', '--env-file', '/dev/null', '-p', project,
    '-f', 'docker-compose.yml', '-f', 'tests/handoff.yml', ...args], {
    env: { PATH: process.env.PATH, HOME: process.env.HOME, BIND_IP: '127.0.0.1',
      IMAGE_TAG: 'tuner-handoff', HTTP_PORT: '19090', ICE_PORT: '19189', AUDIO_PORT: '19643' },
    encoding: 'utf8', timeout: 300000,
  });
}

const api = 'http://127.0.0.1:19090';
const udp = dgram.createSocket('udp4');
const browser = await chromium.launch();
udp.bind(0, '127.0.0.1');

async function ready(port) {
  for (let i = 0; i < 80; i++) {
    if (await fetch('http://127.0.0.1:' + port + '/healthz', {signal: AbortSignal.timeout(1000)})
      .then(r => r.ok).catch(() => false)) return;
    await pause(250);
  }
  throw new Error('Not ready on ' + port);
}

async function listener(port) {
  const page = await browser.newPage();
  await page.route('**/*', r => r.request().url().startsWith(api + '/') ? r.continue() : r.abort());
  await page.addInitScript(() => {
    localStorage.tunedChannels = JSON.stringify({42:[101]});
    localStorage['norasector:pin'] = '42:101';
    localStorage['norasector:auto-connect'] = '1';
    window.tunes = [];
    window.RTCPeerConnection = class extends RTCPeerConnection {
      constructor(config) {
        super(config);
        window.peer = this;
        this.addEventListener('datachannel', ({channel}) => channel.addEventListener('message', e => {
          const msg = JSON.parse(e.data);
          if (msg.type === 'channels_tuned') window.tunes.push(msg);
        }));
      }
    };
  });
  await page.goto(api);
  await connected(page, port);
  return page;
}

async function connected(page, port) {
  await page.waitForFunction(p => window.peer?.connectionState === 'connected'
    && window.peer.remoteDescription?.sdp.includes(' ' + p + ' typ host')
    && window.tunes.at(-1)?.priority?.tgid === 101, port, {timeout: 18000});
  assert.deepEqual(await page.evaluate(() => window.tunes.at(-1).tgids), {42:[101]});
}

async function audio(pages) {
  for (let i = 0; i < 30; i++) {
    const frame = [8,42,16,101,24,77,32,160,156,1,48,i,58,3,0xf8,0xff,0xfe];
    udp.send(Buffer.from([frame.length,0,...frame]), 19642, '127.0.0.1');
    await pause(20);
  }
  await Promise.all(pages.map(page => page.waitForFunction(async () =>
    [...(await window.peer.getStats()).values()].some(s => s.type === 'inbound-rtp' && s.packetsReceived >= 20),
    null, {timeout:5000})));
}

try {
  compose('build', 'scanner');
  compose('up', '-d', 'scanner');
  await ready(19090);
  // The installed release exits without closing its WebRTC connections.
  compose('up', '-d', 'audio', 'legacy');
  const first = await listener(19184);
  compose('up', '-d', 'blue');
  await ready(19180);
  const duringUpgrade = await listener(19184);
  await duringUpgrade.close();
  await first.evaluate(() => { window.tunes = []; });
  const upgrade = Date.now();
  compose('kill', '-s', 'KILL', 'legacy');
  await connected(first, 19181);
  console.log('First upgrade reconnected after legacy metrics expired in', Date.now() - upgrade, 'ms');
  await audio([first]);
  compose('up', '-d', 'green');
  await ready(19183);
  const pages = [first, await listener(19181)];
  await audio(pages);
  await Promise.all(pages.map(p => p.evaluate(() => { window.tunes = []; })));
  const start = Date.now();
  compose('stop', 'blue');
  await Promise.all(pages.map(p => connected(p, 19182)));
  console.log('Both browsers reconnected with their pin in', Date.now() - start, 'ms');
  await audio(pages);
  console.log('Both browsers received audio on the replacement tuner');
  // A dead owner cannot hold up new offers for the whole 15-second SDP timeout.
  compose('up', '-d', 'blue');
  await ready(19180);
  compose('kill', '-s', 'KILL', 'green');
  const recovery = Date.now();
  const fresh = await listener(19181);
  console.log('New listener connected after abrupt shutdown in', Date.now() - recovery, 'ms');
  await audio([fresh]);
} catch (error) {
  console.error(compose('logs', '--tail', '12', 'blue', 'green', 'scanner'));
  throw error;
} finally {
  await browser.close();
  udp.close();
  compose('down', '--volumes', '--remove-orphans');
}
