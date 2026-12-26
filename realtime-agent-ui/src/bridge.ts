// The page's side of the bridge to the app (docs/code/bridge.md): requests `{id, method, params}` go out as
// JSON text through the host's channel; answers `{id, result}` or `{id, error}` and events
// `{event, data}` come back through `window.raBridge.receive(text)`.

/** An answer `{id, error}`: what failed, in words for the user, and its kind. */
export class BridgeError extends Error {
  constructor(
    readonly code: string,
    message: string,
  ) {
    super(message);
    this.name = "BridgeError";
  }
}

type Answer = { id: number; result?: unknown; error?: { code: string; message: string } };
type Event = { event: string; data: unknown };

export class Bridge {
  private next = 1;
  private waiting = new Map<number, { resolve: (v: unknown) => void; reject: (e: unknown) => void }>();
  private listeners = new Map<string, Set<(data: unknown) => void>>();

  /** `send` hands one JSON text to the app. */
  constructor(private readonly send: (text: string) => void) {}

  /** Asks the app; resolves with its result, rejects with a `BridgeError`. */
  call<T = unknown>(method: string, params: object = {}): Promise<T> {
    const id = this.next++;
    return new Promise<T>((resolve, reject) => {
      this.waiting.set(id, { resolve: resolve as (v: unknown) => void, reject });
      this.send(JSON.stringify({ id, method, params }));
    });
  }

  /** Listens to one event; the function returned stops listening. */
  on<T = unknown>(event: string, listener: (data: T) => void): () => void {
    const set = this.listeners.get(event) ?? new Set();
    set.add(listener as (data: unknown) => void);
    this.listeners.set(event, set);
    return () => set.delete(listener as (data: unknown) => void);
  }

  /** What the app sends: an answer or an event, as JSON text. */
  receive(text: string): void {
    const message = JSON.parse(text) as Answer | Event;
    if ("event" in message) {
      this.listeners.get(message.event)?.forEach((listener) => listener(message.data));
      return;
    }
    const waiter = this.waiting.get(message.id);
    if (!waiter) return;
    this.waiting.delete(message.id);
    if (message.error) waiter.reject(new BridgeError(message.error.code, message.error.message));
    else waiter.resolve(message.result ?? null);
  }
}
