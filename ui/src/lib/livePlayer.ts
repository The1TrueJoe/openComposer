/** Plays a camera's RTSP video in a `<video>`: openComposer reads the stream, puts its H.264 or
 *  H.265 frames into fragmented MP4 and sends them over a WebSocket (camera_live.rs). The first
 *  message names the codec; the webview decides whether it can decode it, and this says so
 *  in words when it can't. Nothing is decoded in JavaScript. */

type MS = MediaSource;

/** The Media Source this webview has: `ManagedMediaSource` where plain MSE is missing. */
function mediaSource(): (new () => MS) | null {
  const w = window as unknown as { MediaSource?: new () => MS; ManagedMediaSource?: new () => MS };
  return w.MediaSource ?? w.ManagedMediaSource ?? null;
}

/** Whether this window can play a stream of this MIME type (`video/mp4; codecs="…"`). */
export function canPlay(mime: string): boolean {
  const M = mediaSource() as unknown as { isTypeSupported?: (t: string) => boolean } | null;
  return !!M?.isTypeSupported?.(mime);
}

/** The mime for an RFC 6381 codec string, as the backend names it. */
export const mimeOf = (codec: string) => `video/mp4; codecs="${codec}"`;

/** Why an H.265 stream may not play here, for this platform's webview. */
export function h265Hint(): string {
  const ua = navigator.userAgent;
  if (/Windows/.test(ua)) return "On Windows the window plays H.265 only with the HEVC Video Extensions installed and a graphics card that decodes it.";
  if (/Linux/.test(ua)) return "On Linux the window needs a GStreamer H.265 decoder (for example gstreamer1.0-libav).";
  if (/Mac/.test(ua)) return "This Mac's webview didn't take it; macOS 11 and later usually play H.265.";
  return "Not every webview decodes H.265.";
}

export type PlayerState =
  | { kind: "connecting" }
  | { kind: "playing"; codec: string; name: string; width: number; height: number }
  /** `stalled`: the window took the codec but drew nothing (WebKitGTK without a decoder does). */
  | { kind: "unsupported"; codec: string; name: string; stalled?: boolean }
  | { kind: "error"; error: string };

interface Init { type: "init"; codec: string; name: string; mime: string; width: number; height: number }

/** Start playing `wsUrl` into `video`; returns a stop function. */
export function playLive(video: HTMLVideoElement, wsUrl: string, onState: (s: PlayerState) => void): () => void {
  const M = mediaSource();
  let stopped = false;
  let ms: MS | null = null;
  let sb: SourceBuffer | null = null;
  let mime = "";
  const queue: ArrayBuffer[] = [];
  let watch = 0;
  const ws = new WebSocket(wsUrl);
  ws.binaryType = "arraybuffer";

  const fail = (error: string) => {
    if (stopped) return;
    onState({ kind: "error", error });
    stop();
  };

  // Live: stay near the newest frame, and drop what is long past so memory stays flat.
  const keepUp = () => {
    if (!sb || sb.updating || !sb.buffered.length) return;
    const end = sb.buffered.end(sb.buffered.length - 1);
    const start = sb.buffered.start(0);
    if (video.paused) video.play().catch(() => {});
    if (end - video.currentTime > 1.5 || video.currentTime < start) video.currentTime = Math.max(start, end - 0.3);
    if (video.currentTime - start > 30) {
      try { sb.remove(start, video.currentTime - 10); } catch { /* busy; next time */ }
    }
  };

  const pump = () => {
    if (!sb || sb.updating || !queue.length) return;
    try {
      sb.appendBuffer(queue.shift()!);
    } catch (e) {
      // A full buffer: drop the oldest and go on rather than stopping the picture.
      if ((e as DOMException).name === "QuotaExceededError" && sb.buffered.length) {
        try { sb.remove(sb.buffered.start(0), video.currentTime - 2); } catch { /* ignore */ }
      } else {
        fail(`The window refused the video: ${(e as Error).message}`);
      }
    }
  };

  const start = async (init: Init) => {
    if (!M || !canPlay(init.mime)) {
      onState({ kind: "unsupported", codec: init.codec, name: init.name });
      stop();
      return;
    }
    if (sb) {
      // New parameters mid-stream: a new init segment follows; switch type if the codec changed.
      if (init.mime !== mime && "changeType" in sb) (sb as SourceBuffer & { changeType: (t: string) => void }).changeType(init.mime);
      mime = init.mime;
      return;
    }
    mime = init.mime;
    ms = new M();
    // ManagedMediaSource only streams to a video that won't hand off to AirPlay.
    (video as HTMLVideoElement & { disableRemotePlayback?: boolean }).disableRemotePlayback = true;
    video.src = URL.createObjectURL(ms);
    await new Promise<void>((r) => ms!.addEventListener("sourceopen", () => r(), { once: true }));
    if (stopped) return;
    try {
      sb = ms.addSourceBuffer(init.mime);
    } catch {
      onState({ kind: "unsupported", codec: init.codec, name: init.name });
      stop();
      return;
    }
    sb.addEventListener("updateend", () => { keepUp(); pump(); });
    sb.addEventListener("error", () => fail("The window couldn't decode the video."));
    onState({ kind: "playing", codec: init.codec, name: init.name, width: init.width, height: init.height });
    pump();
    // A webview can say yes to a codec and then never draw it: seconds of video buffered and
    // no frame shown means it can't. Checked until the first frame shows.
    const since = Date.now();
    watch = window.setInterval(() => {
      const shown = video.getVideoPlaybackQuality?.().totalVideoFrames ?? (video.currentTime > 0 ? 1 : 0);
      if (stopped || shown > 0) { clearInterval(watch); return; }
      const have = sb?.buffered.length ? sb.buffered.end(sb.buffered.length - 1) - sb.buffered.start(0) : 0;
      if (Date.now() - since >= 8000 && have > 2) {
        onState({ kind: "unsupported", codec: init.codec, name: init.name, stalled: true });
        stop();
      }
    }, 2000);
  };

  let pending: Promise<void> = Promise.resolve();
  ws.onmessage = (m) => {
    if (typeof m.data === "string") {
      const msg = JSON.parse(m.data) as Init | { type: "error"; error: string };
      if (msg.type === "error") fail(msg.error);
      else pending = pending.then(() => start(msg));
      return;
    }
    // Fragments decode in order from the last key frame, so none is dropped here; keepUp
    // jumps to the newest picture instead.
    queue.push(m.data as ArrayBuffer);
    pending.then(pump);
  };
  ws.onerror = () => fail("openComposer's video connection failed.");
  ws.onclose = () => { if (!stopped) fail("The video stream ended."); };
  video.addEventListener("error", () => fail("The window couldn't decode the video."));
  onState({ kind: "connecting" });

  function stop() {
    if (stopped) return;
    stopped = true;
    clearInterval(watch);
    ws.onclose = null;
    try { ws.close(); } catch { /* already closed */ }
    try { if (ms?.readyState === "open") ms.endOfStream(); } catch { /* ignore */ }
    if (video.src.startsWith("blob:")) URL.revokeObjectURL(video.src);
  }
  return stop;
}
