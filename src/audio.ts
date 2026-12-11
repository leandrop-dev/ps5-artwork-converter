// Music tab: load a track, pick the excerpt, preview the loop.
import { Channel, invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import WaveSurfer from "wavesurfer.js";
import RegionsPlugin, { type Region } from "wavesurfer.js/plugins/regions";
import { $, setStatus } from "./ui";

export interface AudioSettings {
  start: number;
  length: number;
  kbps: number;
  fadeInMs: number;
  fadeOutMs: number;
  normalise: boolean;
}

const SAMPLE_RATE = 48000;
/** Default excerpt length, a little under the hard limit. */
const DEFAULT_SECONDS = 85;

export function setupAudio(onLoaded: () => void) {
  const url = $<HTMLInputElement>("#audio-url");
  const status = $("#audio-status");
  const editor = $("#audio-editor");
  const startInput = $<HTMLInputElement>("#start");
  const lengthInput = $<HTMLInputElement>("#length");
  const kbpsSelect = $<HTMLSelectElement>("#kbps");
  const fadeIn = $<HTMLInputElement>("#fade-in");
  const fadeOut = $<HTMLInputElement>("#fade-out");
  const normalise = $<HTMLInputElement>("#normalise");
  const play = $<HTMLButtonElement>("#play");
  const playhead = $("#playhead");

  const limits = new Map<number, number>();
  let wave: WaveSurfer | null = null;
  let region: Region | null = null;
  let duration = 0;
  let start = 0;
  let length = 0;
  let context: AudioContext | null = null;
  let playing: AudioBufferSourceNode | null = null;
  /** Bumped on every stop, so a slow render cannot start stale audio. */
  let playRequest = 0;

  const ready = invoke<{ kbps: number; maxSeconds: number }[]>("audio_limits").then((list) => {
    for (const { kbps, maxSeconds } of list.reverse()) {
      limits.set(kbps, maxSeconds);
      kbpsSelect.add(new Option(`${kbps} kb/s · up to ${Math.floor(maxSeconds)} s`, String(kbps)));
    }
  });

  const kbps = () => Number(kbpsSelect.value);
  const maxLength = () => Math.min(duration, limits.get(kbps()) ?? 0);

  function settings(): AudioSettings {
    return {
      start,
      length,
      kbps: kbps(),
      fadeInMs: Math.max(0, Math.round(Number(fadeIn.value) || 0)),
      fadeOutMs: Math.max(0, Math.round(Number(fadeOut.value) || 0)),
      normalise: normalise.checked,
    };
  }

  function stop() {
    playRequest++;
    playing?.stop();
    playing = null;
    playhead.hidden = true;
    play.textContent = "▶ Preview loop";
  }

  /** Clamp the selection to the track and the size limit, then redraw it. */
  async function select(nextStart: number, nextLength: number) {
    stop();
    const max = maxLength();
    length = Math.min(max, Math.max(Math.min(1, duration), nextLength || max));
    start = Math.min(duration - length, Math.max(0, nextStart || 0));
    if (region) {
      region.maxLength = max;
      region.setOptions({ start, end: start + length });
    }
    startInput.value = start.toFixed(1);
    lengthInput.value = length.toFixed(1);
    $("#levels").textContent = "";
    const size = await invoke<number>("predicted_size", { seconds: length, kbps: kbps() });
    $<HTMLMeterElement>("#size-meter").value = size;
    $("#size-text").textContent = `${(size / 1048576).toFixed(2)} MB of 2.00 MB`;
  }

  function showTrack(peaks: number[]) {
    wave?.destroy();
    const regions = RegionsPlugin.create();
    wave = WaveSurfer.create({
      container: "#waveform",
      height: 128,
      waveColor: "#4a5270",
      progressColor: "#4a5270",
      cursorWidth: 0,
      interact: false,
      normalize: true,
      peaks: [peaks],
      duration,
      plugins: [regions],
    });
    region = regions.addRegion({
      start: 0,
      end: length,
      color: "rgba(91, 140, 255, 0.3)",
      drag: true,
      resize: true,
      minLength: Math.min(1, duration),
      maxLength: maxLength(),
    });
    region.on("update", stop);
    region.on("update-end", () => select(region!.start, region!.end - region!.start));
  }

  async function load(source: string) {
    stop();
    await ready;
    setStatus(status, "Loading…");
    const onProgress = new Channel<string>();
    onProgress.onmessage = (message) => setStatus(status, message);
    try {
      const info = await invoke<{ seconds: number; peaks: number[] }>("load_audio", { source, onProgress });
      duration = info.seconds;
      length = Math.min(maxLength(), DEFAULT_SECONDS);
      start = 0;
      editor.hidden = false;
      showTrack(info.peaks);
      await select(0, length);
      setStatus(status, `Track length ${duration.toFixed(1)} s`);
      onLoaded();
    } catch (error) {
      setStatus(status, String(error), true);
    }
  }

  async function preview() {
    if (playing) return stop();
    stop();
    const request = playRequest;
    play.textContent = "Preparing…";
    try {
      const bytes = await invoke<ArrayBuffer>("render_excerpt", { settings: settings() });
      if (request !== playRequest) return;
      const data = new Float32Array(bytes);
      const [lufs, peak] = data;
      const frames = (data.length - 2) / 2;
      context ??= new AudioContext({ sampleRate: SAMPLE_RATE });
      await context.resume();
      const buffer = context.createBuffer(2, frames, SAMPLE_RATE);
      for (let channel = 0; channel < 2; channel++) {
        const out = buffer.getChannelData(channel);
        for (let i = 0; i < frames; i++) out[i] = data[2 + i * 2 + channel];
      }
      const node = context.createBufferSource();
      node.buffer = buffer;
      node.loop = true;
      node.connect(context.destination);
      const began = context.currentTime;
      node.start();
      playing = node;
      play.textContent = "■ Stop";
      $("#levels").textContent = Number.isFinite(lufs)
        ? `Loudness ${lufs.toFixed(1)} LUFS, true peak ${peak.toFixed(1)} dBTP` +
          (normalise.checked ? " (console loudness is quiet by design)" : "")
        : "This part is silent.";
      const move = () => {
        if (playing !== node) return;
        const at = start + ((context!.currentTime - began) % buffer.duration);
        playhead.hidden = false;
        playhead.style.left = `${(at / duration) * 100}%`;
        requestAnimationFrame(move);
      };
      move();
    } catch (error) {
      stop();
      setStatus(status, String(error), true);
    }
  }

  $("#audio-form").addEventListener("submit", (e) => {
    e.preventDefault();
    if (url.value.trim()) load(url.value.trim());
  });
  $("#audio-browse").addEventListener("click", async () => {
    const path = await open({
      filters: [{ name: "Audio", extensions: ["mp3", "flac", "wav", "m4a", "aac", "ogg", "mp4"] }],
    });
    if (path) load(path);
  });
  play.addEventListener("click", preview);
  // A typed start is kept, shortening the selection if it would run past the end.
  startInput.addEventListener("change", () => {
    const at = Math.min(Math.max(0, Number(startInput.value) || 0), Math.max(0, duration - 1));
    select(at, Math.min(length, duration - at));
  });
  lengthInput.addEventListener("change", () => select(start, Number(lengthInput.value)));
  kbpsSelect.addEventListener("change", () => select(start, length));
  for (const input of [fadeIn, fadeOut, normalise]) input.addEventListener("change", stop);

  return { load, settings, stop };
}
