<script lang="ts">
  import { getMeterContext } from '../../lib/webrtc/audio.svelte';

  let { receiver, channel, hidden, onsignal, ontrace }: {
    receiver: RTCRtpReceiver | null;
    channel?: string;
    hidden: boolean;
    onsignal: (present: boolean) => void;
    ontrace: (visible: boolean) => void;
  } = $props();
  const interval = 90;
  const pcmPoll = interval / 2;
  const half = 3;
  const speed = (2 * half) / interval; // SVG units per millisecond
  let markers = $state<number[]>([]);
  let dividers = $state<SVGGElement>();
  let trace = $state<SVGPathElement>();
  let available = $state(false);

  let pcm = $state(false);

  $effect(() => {
    available = false;
    if (!receiver) return;
    const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
    const source = receiver;
    const context = !reduced && source.track ? getMeterContext() : undefined;
    let input: MediaStreamAudioSourceNode | undefined;
    let analyser: AnalyserNode | undefined;
    let buffer: Float32Array<ArrayBuffer>;
    let cursor = 0;
    if (context) {
      try {
        // A passive branch only. Connecting to destination would double the audio.
        input = context.createMediaStreamSource(new MediaStream([source.track]));
        const node = context.createAnalyser();
        node.fftSize = 16384;
        buffer = new Float32Array(node.fftSize);
        input.connect(node);
        analyser = node;
        cursor = Math.round(context.currentTime * context.sampleRate);
      } catch {
        input?.disconnect();
      }
    }
    let disposed = false;
    let timer: ReturnType<typeof setTimeout>;
    let previous: { energy: number; duration: number } | undefined;
    const start = performance.now();
    let previousChannel: string | undefined;
    markers = [];
    const samples: { x: number; up: number; down: number }[] = [];
    let frame = 0;
    let dirty = false;
    let painting = false;
    let nextPaint = 0;
    const paintInterval = 1000 / 60;
    const traceLifetime = 4200;
    let lastSound = -Infinity;
    let lastProbe = start;
    let release: ReturnType<typeof setTimeout>;
    function sound() {
      lastSound = performance.now();
      onsignal(true);
      clearTimeout(release);
      // Bridge brief pauses between syllables, even if the next stats read stalls.
      release = setTimeout(() => onsignal(false), 450);
    }

    // Keep a rolling history during replay without animating the covered SVG.
    // This effect only controls paint. It never reconnects the audio graph.
    $effect(() => {
      painting = !hidden && !reduced;
      if (!painting) {
        if (frame) dirty = true;
        cancelAnimationFrame(frame);
        frame = 0;
      } else if (dirty && !frame) {
        frame = requestAnimationFrame(draw);
      }
    });

    function queueTrace() {
      const now = performance.now();
      const cutoff = (now - start) * speed - 2 * half;
      while (samples.length && samples[0].x < cutoff) samples.shift();
      if (!frame && now - lastSound >= traceLifetime) {
        samples.length = 0;
        if (!painting) ontrace(false);
        return;
      }
      dirty = true;
      available = true;
      if (painting && !frame) frame = requestAnimationFrame(draw);
    }

    // Keep the peaks on the same time axis. Moving the whole path each frame
    // keeps scrolling independent of the variable latency of getStats().
    function draw(now: number) {
      // Keep the original time axis on high refresh rate displays.
      if (now + 1 < nextPaint) {
        frame = requestAnimationFrame(draw);
        return;
      }
      nextPaint = Math.max(now, nextPaint) + paintInterval;
      const offset = (now - start) * speed;
      // Read the channel in the frame callback so a switch never restarts
      // the audio analysis effect. Silence keeps the last channel identity.
      if (channel && channel !== previousChannel) {
        if (previousChannel) markers.push(offset + 256 + 2 * half);
        previousChannel = channel;
      }
      while (markers.length && markers[0] < offset) markers.shift();
      if (trace) {
        if (dirty) {
          // Alternate the measured high and low within each window.
          // Never connect across a gap in the incoming signal.
          let path = '';
          let lastX = -Infinity;
          let lastY = 24;
          // Horizontal tangents round the extrema without overshooting them.
          function curve(x: number, y: number) {
            const handle = (x - lastX) * 0.8;
            path += `C${(lastX + handle).toFixed(2)} ${lastY} ${(x - handle).toFixed(2)} ${y} ${x} ${y}`;
            lastX = x;
            lastY = y;
          }
          for (const { x, up, down } of samples) {
            if (x - lastX > 3 * half) lastX = -Infinity;
            if (!up && !down) {
              if (Number.isFinite(lastX)) curve(x, 24);
              lastX = -Infinity;
              continue;
            }
            if (!Number.isFinite(lastX)) {
              lastX = x - half;
              lastY = 24;
              path += `M${lastX} 24`;
            }
            curve(x, 24 - up);
            curve(x + half, 24 + down);
          }
          trace.setAttribute('d', path);
          ontrace(path.length > 0);
          dirty = false;
        }
        const shift = `translate(${-offset} 0)`;
        trace.setAttribute('transform', shift);
        if (markers.length) dividers?.setAttribute('transform', shift);
      }
      // Stats may stall or keep reporting tiny peaks below the speech threshold.
      // Expire the trace even when no final silent sample arrives.
      if (now - lastSound >= traceLifetime) {
        samples.length = 0;
        trace?.setAttribute('d', '');
        ontrace(false);
      }
      frame = now - lastSound < traceLifetime || markers.length ? requestAnimationFrame(draw) : 0;
    }

    // Each peak pair covers 90 ms. Read only complete, previously unseen
    // windows from the analyser, even when the timer runs late.
    function readAudio(ctx: AudioContext, node: AnalyserNode) {
      const rate = ctx.sampleRate;
      const step = Math.round((rate * interval) / 1000);
      const end = Math.round(ctx.currentTime * rate);
      // A completed window is already 90 ms old. Center its two peaks
      // around the window midpoint instead of queuing them offscreen.
      const right = 256 + half / 2 + (performance.now() - start) * speed;
      cursor = Math.max(cursor, end - buffer.length);
      if (cursor + step > end) return;
      node.getFloatTimeDomainData(buffer);
      for (; cursor + step <= end; cursor += step) {
        let high = 0;
        let low = 0;
        const first = buffer.length - (end - cursor);
        for (let i = first; i < first + step; i++) {
          high = Math.max(high, buffer[i]);
          low = Math.min(low, buffer[i]);
        }
        if (Math.max(high, -low) > 0.004) sound();
        const x = right - ((end - cursor) / rate) * 1000 * speed;
        samples.push({
          x: Math.round(x * 100) / 100,
          up: Math.round(22 * Math.sqrt(Math.min(1, high))),
          down: Math.round(22 * Math.sqrt(Math.min(1, -low))),
        });
      }
      queueTrace();
    }

    // Leave room for a partial window and scheduling jitter in the analyser.
    // A quiet receiver can batch reads without losing the next onset.
    function pollDelay() {
      if (performance.now() - lastSound < traceLifetime) return pcmPoll;
      const capacity = context ? buffer.length * 1000 / context.sampleRate : 0;
      return Math.max(pcmPoll, Math.min(135, capacity - interval - 30));
    }

    async function sample() {
      if (context?.state === 'running' && analyser) {
        try {
          readAudio(context, analyser);
          // Some mobile browsers report a running AudioContext but supply
          // only zeros. Probe the receiver during silence to detect that case.
          const now = performance.now();
          if (now - lastSound < 300 || now - lastProbe < 400) {
            // The next silence probe must not average the preceding call
            // into its energy delta and falsely disable PCM analysis.
            if (now - lastSound < 300) previous = undefined;
            pcm = true;
            timer = setTimeout(sample, pollDelay());
            return;
          }
          lastProbe = now;
        } catch {
          input?.disconnect();
          analyser = undefined;
        }
      }
      // Fall back to WebRTC levels when Web Audio is unavailable.
      try {
        const report = await source.getStats();
        if (disposed) return;
        let amplitude: number | undefined;
        report.forEach((stat) => {
          if (stat.type !== 'inbound-rtp' || (stat.kind && stat.kind !== 'audio')) return;
          const { audioLevel, totalAudioEnergy: energy, totalSamplesDuration: duration } = stat;
          if (Number.isFinite(audioLevel)) amplitude = audioLevel;
          if (Number.isFinite(energy) && Number.isFinite(duration)) {
            if (previous && duration > previous.duration && energy >= previous.energy) {
              amplitude = Math.sqrt((energy - previous.energy) / (duration - previous.duration));
            }
            if (previous && duration === previous.duration) amplitude = 0;
            previous = { energy, duration };
          }
        });
        // Scale the RMS envelope from -54 to -6 dBFS. No synthesized samples.
        if (amplitude !== undefined && Number.isFinite(amplitude)) {
          const db = 20 * Math.log10(Math.max(0, amplitude));
          const height = Math.round(22 * Math.max(0, Math.min(1, (db + 54) / 48)));
          if (amplitude > 0.002) sound();
          if (reduced) {
            timer = setTimeout(sample, 200);
            return;
          }
          if (analyser && context && context.state === 'running') {
            if (amplitude <= 0.002) {
              timer = setTimeout(sample, pollDelay());
              return;
            }
            // Live RTP energy with a silent analyser. Keep using receiver
            // levels until the track changes instead of dropping the call.
            input?.disconnect();
            analyser = undefined;
          }
          pcm = false;
          samples.push({ x: 258 + (performance.now() - start) * speed, up: height, down: height });
          available = true;
          queueTrace();
        }
        timer = setTimeout(sample, reduced ? 200 : interval);
      } catch {
        // A transient stats failure must not disable the meter for the session.
        if (!disposed) timer = setTimeout(sample, 400);
      }
    }
    sample();
    return () => {
      input?.disconnect();
      disposed = true;
      clearTimeout(release);
      onsignal(false);
      ontrace(false);
      clearTimeout(timer);
      cancelAnimationFrame(frame);
    };
  });
</script>

<svg
  class="waveform"
  data-source={pcm ? 'pcm' : 'levels'}
  viewBox="0 0 256 48"
  preserveAspectRatio="none"
  aria-hidden="true"
>
  <line x1="0" y1="24" x2="256" y2="24" stroke="currentColor" stroke-width="1" opacity=".36" />
  {#if available}
    <path
      bind:this={trace}
      d=""
      stroke="currentColor"
      fill="none"
      stroke-linejoin="round"
      stroke-width="1.25"
      vector-effect="non-scaling-stroke"
      stroke-linecap="round"
    />
    <g bind:this={dividers} stroke="#ffe1bb" stroke-width="1.25" stroke-dasharray="3 3">
      {#each markers as x (x)}
        <line x1={x} x2={x} y1="3" y2="45" />
      {/each}
    </g>
  {/if}
</svg>

<style>
  .waveform {
    width: 100%;
    display: block;
    height: 100%;
    color: var(--scanner-accent);
    overflow: hidden;
    mask-image: linear-gradient(to right, transparent, black 5%, black 98%, transparent);
  }
</style>
