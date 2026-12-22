// What the device keeps for itself, in IndexedDB.
//
// Two stores. "kept" holds the catalog and the last snapshot of each
// substance, so the app opens with something on screen before a single
// request is made. "queue" holds the writes that haven't reached the
// server yet, in the order they were made.
//
// IndexedDB rather than localStorage because a snapshot carries a day of
// chart series, and because the queue has to survive the top-level
// navigation that signing in goes through.
//
// Every call here fails soft: a browser that refuses storage leaves the
// app online-only rather than broken.

const NAME = "halflife";
const VERSION = 1;
const KEPT = "kept";
const QUEUE = "queue";

let opening: Promise<IDBDatabase | null> | null = null;

function open(): Promise<IDBDatabase | null> {
  opening ??= new Promise((resolve) => {
    if (typeof indexedDB === "undefined") return resolve(null);
    const request = indexedDB.open(NAME, VERSION);
    request.onupgradeneeded = () => {
      const db = request.result;
      if (!db.objectStoreNames.contains(KEPT)) db.createObjectStore(KEPT);
      if (!db.objectStoreNames.contains(QUEUE)) {
        db.createObjectStore(QUEUE, { keyPath: "seq", autoIncrement: true });
      }
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => {
      console.warn("no local storage available", request.error);
      resolve(null);
    };
  });
  return opening;
}

function finished<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

/** One transaction, used and awaited without anything in between: a
 *  transaction goes inactive the moment control leaves the task that made
 *  it, so the request has to be issued here and not by the caller. */
async function run<T>(
  store: string,
  mode: IDBTransactionMode,
  work: (store: IDBObjectStore) => IDBRequest<T>,
): Promise<T | null> {
  const db = await open();
  if (!db) return null;
  try {
    return await finished(work(db.transaction(store, mode).objectStore(store)));
  } catch (error) {
    console.warn("local storage failed", error);
    return null;
  }
}

/** The value has to be plain data: a Svelte state proxy can't be
 *  structure-cloned, so callers pass what came off the wire. */
export function keep(key: string, value: unknown): Promise<unknown> {
  return run(KEPT, "readwrite", (store) => store.put(value, key));
}

export async function kept<T>(key: string): Promise<T | null> {
  return ((await run<T>(KEPT, "readonly", (store) => store.get(key))) as T | undefined) ?? null;
}

/** Adds a row to the queue and answers with the number it was given,
 *  which is also its place in the order. */
export async function append<T>(row: T): Promise<number | null> {
  return (await run<IDBValidKey>(QUEUE, "readwrite", (store) => store.add(row))) as number | null;
}

export async function rows<T>(): Promise<({ seq: number } & T)[]> {
  return (await run<({ seq: number } & T)[]>(QUEUE, "readonly", (store) => store.getAll())) ?? [];
}

export function replace<T>(row: { seq: number } & T): Promise<unknown> {
  return run(QUEUE, "readwrite", (store) => store.put(row));
}

export function drop(seq: number): Promise<unknown> {
  return run(QUEUE, "readwrite", (store) => store.delete(seq));
}
