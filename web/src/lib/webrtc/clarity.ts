// One playback-only speech filter. Keep the waveform, recording and RTC track untouched.
export function speechFilter(context: BaseAudioContext, destination: AudioNode) {
  const lowCut = context.createBiquadFilter();
  lowCut.type = 'highpass';
  lowCut.frequency.value = 155;
  lowCut.Q.value = -3; // Web Audio uses dB for high-pass resonance.

  const body = context.createBiquadFilter();
  body.type = 'peaking';
  body.frequency.value = 410;
  body.Q.value = 1;
  body.gain.value = -1.4;

  const presence = context.createBiquadFilter();
  presence.type = 'peaking';
  presence.frequency.value = 2170;
  presence.Q.value = 0.9;
  presence.gain.value = 2.4;

  const compressor = context.createDynamicsCompressor();
  compressor.threshold.value = -22;
  compressor.ratio.value = 2.2;
  compressor.knee.value = 6;
  compressor.attack.value = 0.006;
  compressor.release.value = 0.135;
  // Compensate for the compressor's built-in makeup gain.
  const output = context.createGain();
  output.gain.value = 10 ** (-5 / 20);
  lowCut.connect(body).connect(presence).connect(compressor).connect(output);
  output.connect(destination);
  return lowCut;
}
