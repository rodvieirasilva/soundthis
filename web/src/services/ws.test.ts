import { describe, it, expect, vi, beforeEach } from "vitest";
import { AudioWebSocketClient } from "./ws";

class MockWebSocket {
  static OPEN = 1;
  static CONNECTING = 0;
  static CLOSING = 2;
  static CLOSED = 3;

  readyState = MockWebSocket.CONNECTING;
  binaryType = "";
  onopen: (() => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  onclose: (() => void) | null = null;
  onerror: ((err: unknown) => void) | null = null;

  send = vi.fn();
  close = vi.fn().mockImplementation(() => {
    this.readyState = MockWebSocket.CLOSED;
    this.onclose?.();
  });

  constructor() {
    setTimeout(() => {
      this.readyState = MockWebSocket.OPEN;
      this.onopen?.();
    }, 10);
  }
}

describe("AudioWebSocketClient", () => {
  let callbacks: {
    onAudioData: ReturnType<typeof vi.fn<(buffer: ArrayBuffer) => void>>;
    onOpen: ReturnType<typeof vi.fn<() => void>>;
    onClose: ReturnType<typeof vi.fn<() => void>>;
    onError: ReturnType<typeof vi.fn<(err: Event) => void>>;
    onStatusMessage: ReturnType<typeof vi.fn<(data: unknown) => void>>;
  };

  beforeEach(() => {
    (globalThis as unknown as { WebSocket: unknown }).WebSocket = MockWebSocket;

    callbacks = {
      onAudioData: vi.fn<(buffer: ArrayBuffer) => void>(),
      onOpen: vi.fn<() => void>(),
      onClose: vi.fn<() => void>(),
      onError: vi.fn<(err: Event) => void>(),
      onStatusMessage: vi.fn<(data: unknown) => void>(),
    };
  });

  it("should connect and handle messages", async () => {
    const client = new AudioWebSocketClient(callbacks);
    client.connect();

    // Give time to open
    await new Promise((r) => setTimeout(r, 20));
    expect(callbacks.onOpen).toHaveBeenCalled();

    client.sendClientName("My Phone");

    // Receive binary audio data
    const ws = (client as unknown as { ws: MockWebSocket }).ws;
    const arrayBuffer = new ArrayBuffer(16);
    ws.onmessage?.({ data: arrayBuffer });
    expect(callbacks.onAudioData).toHaveBeenCalledWith(arrayBuffer);

    // Receive JSON status message
    ws.onmessage?.({ data: JSON.stringify({ enabled: true }) });
    expect(callbacks.onStatusMessage).toHaveBeenCalledWith({ enabled: true });

    // Disconnect cleanly
    client.disconnect();
    expect(callbacks.onClose).toHaveBeenCalled();
  });

  it("should send playback state message when toggling playback", async () => {
    const client = new AudioWebSocketClient(callbacks);
    client.connect(false);

    await new Promise((r) => setTimeout(r, 20));
    const ws = (client as unknown as { ws: MockWebSocket }).ws;

    client.setPlaybackState(true);
    expect(ws.send).toHaveBeenCalledWith(JSON.stringify({ type: "playback", playing: true }));

    client.setPlaybackState(false);
    expect(ws.send).toHaveBeenCalledWith(JSON.stringify({ type: "playback", playing: false }));

    client.disconnect();
  });

  it("should handle error event and schedule reconnect", () => {
    vi.useFakeTimers();
    const client = new AudioWebSocketClient(callbacks);
    client.connect();

    const ws = (client as unknown as { ws: MockWebSocket }).ws;
    const errorEvent = new Event("error");
    ws.onerror?.(errorEvent);
    expect(callbacks.onError).toHaveBeenCalled();

    // Trigger close to trigger reconnect
    ws.onclose?.();
    expect(callbacks.onClose).toHaveBeenCalled();

    vi.advanceTimersByTime(2000);
    client.disconnect();
    vi.useRealTimers();
  });

  it("should compute capped exponential backoff reconnect delays", () => {
    const client = new AudioWebSocketClient(callbacks);
    const d0 = client.nextReconnectDelayMs();
    expect(d0).toBeGreaterThanOrEqual(1000);
    expect(d0).toBeLessThanOrEqual(15000);

    (client as unknown as { reconnectAttempts: number }).reconnectAttempts = 20;
    const dMax = client.nextReconnectDelayMs();
    expect(dMax).toBeLessThanOrEqual(18000);
    expect(dMax).toBeGreaterThanOrEqual(12000);
  });
});
