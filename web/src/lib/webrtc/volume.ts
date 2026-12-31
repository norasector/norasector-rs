export const maxVolume = 300;

// Leave attenuation linear. Above unity, give speech about +9.6 dB at
// 200% and +15.3 dB at 300% before limiting individual peaks.
const boostExponent = 1.6;

function gain(percent: number) {
  return percent <= 100 ? percent / 100 : (percent / 100) ** boostExponent;
}

// Keep an existing listener's starting level close to their old linear gain.
export function initialVolume(current: string | null, legacy: string | null) {
  const saved = Number((current ?? legacy) || 100);
  if (!(saved >= 0 && saved <= maxVolume)) return 100;
  if (current !== null || saved <= 100) return saved;
  return Math.round(20 * (saved / 100) ** (1 / boostExponent)) * 5;
}

// Lift quieter live voices before the handoff fade. The audio thread follows
// the stream's power over ~35 ms, even when the page is in the background.
// The detector controls gain only and never feeds a second copy to the output.
export function liveLeveler(context: BaseAudioContext, destination: AudioNode) {
  const input = context.createGain();
  const voice = context.createGain();
  const depth = context.createGain();
  depth.gain.value = 0;

  // Scale power so that the useful speech range fills the lookup table.
  // Above 1/16 RMS the detector saturates and applies no additional lift.
  const power = context.createWaveShaper();
  const scale = 16;
  // Cap only the detector input so a loud alert doesn't mask the voice
  // immediately following it. The audio itself still goes through unchanged.
  power.curve = Float32Array.from({ length: 8193 }, (_, i) => Math.min(4, (scale * (i / 4096 - 1)) ** 2));
  const pole = Math.exp(-1 / (context.sampleRate * 0.035));
  const average = context.createIIRFilter([1 - pole], [1, -pole]);
  const lift = context.createWaveShaper();
  lift.curve = Float32Array.from({ length: 16385 }, (_, i) => {
    const rms = Math.sqrt(Math.max(0, i / 8192 - 1)) / scale;
    if (rms <= 0.0015 || rms >= 0.046) return 0;
    // Fade in above the noise floor. Cap the extra gain at 4x (+12 dB)
    // including the voice node's existing unity gain.
    const gate = Math.min(1, (rms - 0.0015) / 0.002);
    return gate * Math.min(3, (0.046 / rms) ** 0.75 - 1);
  });
  input.connect(power).connect(average).connect(lift).connect(depth).connect(voice.gain);
  input.connect(voice).connect(destination);
  return {
    input,
    setLevel(percent: number) {
      const amount = Math.max(0, (percent - 100) / (maxVolume - 100));
      depth.gain.setTargetAtTime(amount, context.currentTime, 0.02);
    },
  };
}

// A dispatch tone or a mic click shouldn't turn down the next syllable.
// Round off only the individual samples above the knee. Scale the signal
// into the WaveShaper's [-1, 1] input range before applying the curve.
function peakLimiter(context: BaseAudioContext) {
  const range = context.createGain();
  const maxGain = gain(maxVolume);
  range.gain.value = 1 / maxGain;
  const shaper = context.createWaveShaper();
  const knee = 0.65;
  const headroom = 0.97 - knee;
  shaper.curve = Float32Array.from({ length: 4097 }, (_, i) => {
    const x = ((i - 2048) / 2048) * maxGain;
    const excess = Math.abs(x) - knee;
    if (excess <= 0) return x;
    return Math.sign(x) * (knee + headroom * Math.tanh(excess / headroom));
  });
  range.connect(shaper).connect(context.destination);
  return range;
}

// Live, rewind and recordings share a single output stage.
export function playbackVolume(context: BaseAudioContext, percent: number) {
  const input = context.createGain();
  input.gain.value = gain(percent);
  input.connect(context.destination);
  let limiter: GainNode | undefined;
  let boosting = false;

  function setLevel(level: number) {
    if (boosting !== (level > 100)) {
      limiter ??= peakLimiter(context);
      if (boosting) {
        // Don't send the tail of the boost ramp straight to the speakers.
        input.gain.setValueAtTime(1, context.currentTime);
      }
      boosting = level > 100;
      input.disconnect();
      input.connect(boosting ? limiter : context.destination);
    }
    if (level !== percent) {
      input.gain.setTargetAtTime(gain(level), context.currentTime, 0.01);
      percent = level;
    }
  }
  setLevel(percent);
  return { input, setLevel };
}
