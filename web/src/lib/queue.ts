// The writes that haven't reached the server yet, in the order they were
// made.
//
// A dose goes into the queue before it is sent, so a tap is never lost to
// a dead connection, a closed tab or a session that expired an hour ago.
// Dose ids are ours, so a write replayed after a lost answer is recognised
// by the server rather than duplicated.
//
// Background Sync isn't used: iOS doesn't have it. The queue is flushed on
// start, when the app comes back to the foreground, when the browser says
// it is online again, and after every new entry.

import { ApiError, api } from "./api";
import { append, drop, replace, rows } from "./db";

export type LoggedDose = { id: string; variant_id: string; taken_at: string };

export type Write =
  | { kind: "log"; dose: LoggedDose }
  | { kind: "correct"; id: string; taken_at: string }
  | { kind: "delete"; id: string };

type Row = { seq: number; write: Write };

export type Flush = {
  /** Writes still waiting when this attempt ended. */
  left: number;
  /** Why it stopped early, if it did. The queue is kept either way. */
  stopped: "network" | "signed-out" | "server" | null;
  /** What the server said when it stopped for "server". */
  message: string | null;
  /** Writes the server refused outright. They are off the queue: a
   *  refusal that would be the same next time can only block the rest. */
  refused: string[];
};

export function enqueue(write: Write): Promise<number | null> {
  return append({ write });
}

export async function pending(): Promise<Write[]> {
  return (await rows<{ write: Write }>()).map((row) => row.write);
}

/** The doses in the queue, for the list to show as not yet sent. */
export async function pendingDoses(): Promise<LoggedDose[]> {
  return (await pending()).flatMap((write) => (write.kind === "log" ? [write.dose] : []));
}

let running: Promise<Flush> | null = null;

/** One flush at a time, however many things ask for one at once. They
 *  queue up behind each other rather than sharing an answer, so a write
 *  added while a flush was already under way isn't left behind by it. */
export function flush(): Promise<Flush> {
  const mine: Promise<Flush> = (running ?? Promise.resolve())
    .catch(() => undefined)
    .then(() => send());
  running = mine;
  void mine.catch(() => undefined).then(() => {
    if (running === mine) running = null;
  });
  return mine;
}

async function send(): Promise<Flush> {
  const refused: string[] = [];
  const left = async () => (await rows()).length;

  for (const { seq, write } of await rows<{ write: Write }>()) {
    try {
      await perform(write);
    } catch (error) {
      if (!(error instanceof ApiError)) throw error;
      // Nothing is dropped for a reason that might not be there next
      // time: no network, no session, or a server having a bad moment.
      if (error.status === 0) return { left: await left(), stopped: "network", message: null, refused };
      if (error.signedOut) return { left: await left(), stopped: "signed-out", message: null, refused };
      if (error.status >= 500) {
        return { left: await left(), stopped: "server", message: error.message, refused };
      }
      // A dose that is already gone makes a deletion or a correction
      // pointless rather than wrong, and that is not worth a word.
      if (!(error.status === 404 && write.kind !== "log")) refused.push(error.message);
    }
    await drop(seq);
  }

  return { left: await left(), stopped: null, message: null, refused };
}

function perform(write: Write): Promise<unknown> {
  if (write.kind === "log") return api.logDose(write.dose);
  if (write.kind === "correct") return api.correctDose(write.id, write.taken_at);
  return api.deleteDose(write.id);
}

/** Moving a dose that hasn't been sent yet changes the entry in the
 *  queue, rather than sending a correction for something the server has
 *  never heard of. True if it was still in there. */
export async function amendDose(id: string, takenAt: string): Promise<boolean> {
  await running;
  const row = await find(id);
  if (!row) return false;
  await replace({ seq: row.seq, write: { kind: "log", dose: { ...row.dose, taken_at: takenAt } } });
  return true;
}

/** The same for a dose deleted before it was ever sent: the entry is
 *  taken out, and the server is told nothing. */
export async function cancelDose(id: string): Promise<boolean> {
  await running;
  const row = await find(id);
  if (!row) return false;
  await drop(row.seq);
  return true;
}

async function find(id: string): Promise<{ seq: number; dose: LoggedDose } | null> {
  for (const row of await rows<{ write: Write }>()) {
    if (row.write.kind === "log" && row.write.dose.id === id) return { seq: row.seq, dose: row.write.dose };
  }
  return null;
}
