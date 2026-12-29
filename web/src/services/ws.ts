export interface WSClientCallbacks {
  onAudioData: (buffer: ArrayBuffer) => void;
  onOpen: () => void;
  onClose: () => void;
  onError: (err: Event) => void;
  onStatusMessage?: (data: unknown) => void;
}

const BASE_RECONNECT_MS = 1000;
const MAX_RECONNECT_MS = 15000;

export class AudioWebSocketClient {
  private ws: WebSocket | null = null;
  private callbacks: WSClientCallbacks;
  private reconnectTimer: number | null = null;
  private reconnectAttempts = 0;
  private shouldConnect = true;
  private isListening = false;

  constructor(callbacks: WSClientCallbacks) {
    this.callbacks = callbacks;
  }

  public connect(listen = false): void {
    this.shouldConnect = true;
    this.isListening = listen;
    if (this.ws && (this.ws.readyState === WebSocket.OPEN || this.ws.readyState === WebSocket.CONNECTING)) {
      return;
    }

    const proto = window.location.protocol === "https:" ? "wss:" : "ws:";
    const url = `${proto}//${window.location.host}/ws?listen=${listen ? "1" : "0"}`;

    try {
      this.ws = new WebSocket(url);
      this.ws.binaryType = "arraybuffer";

      this.ws.onopen = () => {
        this.reconnectAttempts = 0;
        if (this.reconnectTimer) {
          clearTimeout(this.reconnectTimer);
          this.reconnectTimer = null;
        }
        if (this.isListening) {
          this.setPlaybackState(true);
        }
        this.callbacks.onOpen();
      };

      this.ws.onmessage = (event: MessageEvent) => {
        if (event.data instanceof ArrayBuffer) {
          this.callbacks.onAudioData(event.data);
        } else if (typeof event.data === "string") {
          try {
            const parsed = JSON.parse(event.data);
            this.callbacks.onStatusMessage?.(parsed);
          } catch {
            // Ignore non-JSON control messages
          }
        }
      };

      this.ws.onclose = () => {
        this.callbacks.onClose();
        if (this.shouldConnect) {
          this.scheduleReconnect();
        }
      };

      this.ws.onerror = (err) => {
        this.callbacks.onError(err);
      };
    } catch {
      this.scheduleReconnect();
    }
  }

  public sendClientName(name: string): void {
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify({ type: "identify", name }));
    }
  }

  public setPlaybackState(playing: boolean): void {
    this.isListening = playing;
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify({ type: "playback", playing }));
    }
  }

  public disconnect(): void {
    this.shouldConnect = false;
    this.reconnectAttempts = 0;
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    if (this.ws) {
      this.ws.close();
      this.ws = null;
    }
  }

  public nextReconnectDelayMs(): number {
    const exp = Math.min(MAX_RECONNECT_MS, BASE_RECONNECT_MS * Math.pow(1.6, this.reconnectAttempts));
    const jitter = exp * 0.2 * (Math.random() * 2 - 1);
    return Math.max(BASE_RECONNECT_MS, Math.round(exp + jitter));
  }

  private scheduleReconnect(): void {
    if (this.reconnectTimer !== null) return;
    const delay = this.nextReconnectDelayMs();
    this.reconnectAttempts++;
    this.reconnectTimer = window.setTimeout(() => {
      this.reconnectTimer = null;
      if (this.shouldConnect) {
        this.connect(this.isListening);
      }
    }, delay);
  }
}
