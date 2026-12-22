// What the whole app is currently showing, and the actions that change it.
//
// Keeping it in one place means the components stay presentational: they
// read these fields and call these functions, and none of them talks to the
// server directly.

import {
  ApiError,
  api,
  type Amount,
  type Catalog,
  type Component,
  type Dose,
  type Product,
  type Snapshot,
  type Substance,
  type Variant,
  type Weight,
} from "./api";
import { keep, kept } from "./db";
import type { View } from "./format";
import { amendDose, cancelDose, enqueue, flush, pendingDoses, type LoggedDose } from "./queue";

/** Which variant was last used for each substance, so the log button is
 *  ready with the right one. Kept on the device, not the server: it is a
 *  habit of this phone, not a fact about the doses. */
const CHOICES = "halflife.choices";

type Choice = { productId: string; variantId: string };

export const app = $state({
  catalog: null as Catalog | null,
  snapshot: null as Snapshot | null,
  substanceId: null as string | null,
  view: "concentration" as View,
  screen: "main" as "main" | "doses" | "settings",
  /** The recent-doses list, newest first, as far as it has been paged. */
  doses: [] as Dose[],
  /** Whether the last page came back full, so there may be more behind it. */
  olderDoses: false,
  /** The body weight history, oldest first, for the settings screen. */
  weights: [] as Weight[],
  /** A 401. Treated as being offline: a prompt is shown, nothing is
   *  blocked. */
  signedOut: false,
  /** No network at all. Like a lapsed session, it is a state the app
   *  shows and works in, not an error. */
  offline: false,
  /** Doses logged on this device that the server hasn't taken yet. */
  pending: [] as LoggedDose[],
  /** Anything else that went wrong, shown and then dismissed. */
  error: null as string | null,
  loading: true,
  /** Set briefly after a dose is logged, for the button's pulse. */
  justLogged: false,
  choices: readChoices(),
});

function readChoices(): Record<string, Choice> {
  try {
    return JSON.parse(localStorage.getItem(CHOICES) ?? "{}");
  } catch {
    return {};
  }
}

function rememberChoice(substanceId: string, choice: Choice) {
  app.choices[substanceId] = choice;
  localStorage.setItem(CHOICES, JSON.stringify(app.choices));
}

/** Runs every request through the same handling, so a lapsed session puts
 *  the whole app into its signed-out state exactly once. */
async function attempt<T>(work: () => Promise<T>): Promise<T | null> {
  try {
    const result = await work();
    app.signedOut = false;
    app.offline = false;
    return result;
  } catch (error) {
    if (error instanceof ApiError && error.unreachable) {
      app.offline = true;
    } else if (error instanceof ApiError && error.signedOut) {
      app.signedOut = true;
    } else if (error instanceof ApiError) {
      app.error = error.message;
    } else {
      throw error;
    }
    return null;
  }
}

/** True while what is on screen came from storage rather than from the
 *  server just now: the main page dims it and says how old it is. */
export function stale() {
  return app.offline || app.signedOut;
}

/** Sends what is queued, and brings the app's idea of the connection
 *  into line with what happened. */
export async function sync() {
  const result = await flush();
  app.pending = await pendingDoses();
  if (result.stopped === "network") app.offline = true;
  if (result.stopped === "signed-out") app.signedOut = true;
  if (result.stopped === "server") app.error = result.message;
  if (result.refused.length > 0) app.error = result.refused[0];
  return result;
}

export async function load() {
  app.loading = true;
  // Whatever the device already has goes on screen first, so an app
  // opened in a lift shows the last reading instead of a spinner.
  if (await showKept()) app.loading = false;
  app.pending = await pendingDoses();

  await sync();
  const catalog = await attempt(() => api.catalog());
  if (catalog) {
    app.catalog = catalog;
    await keep("catalog", catalog);
  }
  // An empty catalog has no snapshot to ask for; the setup screen is what
  // that account needs, not an error.
  if ((app.catalog?.substances.length ?? 0) > 0) await refresh();
  app.loading = false;
}

/** The catalog and the last snapshot, from this device's own storage.
 *  False when there is nothing kept yet, which is a first run. */
async function showKept(): Promise<boolean> {
  const catalog = await kept<Catalog>("catalog");
  if (!catalog) return false;
  app.catalog = catalog;

  const last = await kept<string>("substance");
  const snapshot = last ? await kept<Snapshot>(`snapshot:${last}`) : null;
  if (snapshot) {
    app.snapshot = snapshot;
    app.substanceId = snapshot.substance_id;
  }
  return true;
}

export async function refresh() {
  const snapshot = await attempt(() => api.snapshot(app.substanceId ?? undefined));
  if (snapshot) {
    app.snapshot = snapshot;
    // The server picks for us on a cold start; follow its choice.
    app.substanceId = snapshot.substance_id;
    await keep(`snapshot:${snapshot.substance_id}`, snapshot);
    await keep("substance", snapshot.substance_id);
    return;
  }

  // Nothing came back, so the screen keeps what it has. If that is a
  // different substance from the one just chosen, the kept copy of this
  // one is the honest thing to show; without one, the choice can't be
  // honoured at all, because only the server can work it out.
  const chosen = app.substanceId;
  if (!chosen || !app.snapshot || chosen === app.snapshot.substance_id) return;
  const cached = await kept<Snapshot>(`snapshot:${chosen}`);
  if (cached) app.snapshot = cached;
  else app.substanceId = app.snapshot.substance_id;
}

/** How many doses a page of the list holds. Enough that a day or two of
 *  them arrives in one request. */
const PAGE = 50;

/** The list is fetched afresh whenever the screen opens, so a correction
 *  made on another device shows up. Offline, the copy this device last
 *  saw stands in: without it the screen would show only what is queued,
 *  and a dose logged an hour ago couldn't be deleted. */
export async function loadDoses() {
  const page = await attempt(() => api.doses(PAGE));
  if (page) {
    app.doses = page;
    app.olderDoses = page.length === PAGE;
    await keep("doses", page);
    return;
  }

  if (app.doses.length > 0) return;
  const last = await kept<Dose[]>("doses");
  if (last) {
    app.doses = last;
    app.olderDoses = false;
  }
}

export async function loadOlderDoses() {
  const oldest = app.doses.at(-1);
  if (!oldest) return;
  const page = await attempt(() => api.doses(PAGE, oldest.taken_at));
  if (page) {
    app.doses = [...app.doses, ...page];
    app.olderDoses = page.length === PAGE;
  }
}

/** Moving a dose in time changes the level, so the snapshot follows it.
 *
 *  The row moves straight away, because the list is the user's own record
 *  of what they did and shouldn't wait on a network. A dose still in the
 *  queue is moved there instead: the server has never heard of it. */
export async function correctDose(id: string, takenAt: string) {
  app.doses = app.doses
    .map((dose) => (dose.id === id ? { ...dose, taken_at: takenAt } : dose))
    .sort((a, b) => b.taken_at.localeCompare(a.taken_at));

  if (!(await amendDose(id, takenAt))) await enqueue({ kind: "correct", id, taken_at: takenAt });
  await afterWriting();
}

/** A dose that was never sent is simply dropped from the queue. One the
 *  server has is deleted there. */
export async function removeDose(id: string) {
  app.doses = app.doses.filter((dose) => dose.id !== id);

  if (!(await cancelDose(id))) await enqueue({ kind: "delete", id });
  await afterWriting();
}

/** Send what is queued, then read back what the server now holds. While
 *  offline both are no-ops, and the screen keeps what it was shown. */
async function afterWriting() {
  await sync();
  await loadDoses();
  await refresh();
  // Including the edit just made, which offline is the only record of it.
  await keep("doses", $state.snapshot(app.doses));
}

export async function showDoses() {
  app.screen = "doses";
  await loadDoses();
}

export function showMain() {
  app.screen = "main";
}

export async function showSettings() {
  app.screen = "settings";
  await loadWeights();
}

export async function loadWeights() {
  const weights = await attempt(() => api.weights());
  if (weights) app.weights = weights;
}

/** A weight changes every concentration the model has ever worked out,
 *  past ones included, so the snapshot is read back after it. */
export async function addWeight(measuredAt: string, kg: number) {
  const added = await attempt(() => api.addWeight(measuredAt, kg));
  if (!added) return;
  await loadWeights();
  await refresh();
}

export async function removeWeight(id: string) {
  await attempt(() => api.deleteWeight(id));
  await loadWeights();
  await refresh();
}

/** Every catalog edit ends the same way. A parameter of the model moves
 *  every number on the main page, so both are read back from the server
 *  rather than patched up here. */
async function afterCatalogEdit<T>(saved: T | null): Promise<T | null> {
  if (saved === null) return null;
  const catalog = await attempt(() => api.catalog());
  if (catalog) {
    app.catalog = catalog;
    await keep("catalog", catalog);
  }
  await refresh();
  return saved;
}

export async function addSubstance(substance: Partial<Substance>) {
  return afterCatalogEdit(await attempt(() => api.addSubstance(substance)));
}

export async function editSubstance(id: string, edit: Partial<Substance>) {
  return afterCatalogEdit(await attempt(() => api.editSubstance(id, edit)));
}

export async function addProduct(product: { name: string; components: Component[] }) {
  return afterCatalogEdit(await attempt(() => api.addProduct(product)));
}

export async function editProduct(
  id: string,
  edit: { name?: string; archived?: boolean; components?: Component[] },
) {
  return afterCatalogEdit(await attempt(() => api.editProduct(id, edit)));
}

export async function addVariant(variant: { product_id: string; name: string; amounts: Amount[] }) {
  return afterCatalogEdit(await attempt(() => api.addVariant(variant)));
}

export async function editVariant(
  id: string,
  edit: { name?: string; archived?: boolean; amounts?: Amount[] },
) {
  return afterCatalogEdit(await attempt(() => api.editVariant(id, edit)));
}

/** The substances worth cycling through: the ones still in use. */
export function activeSubstances() {
  return app.catalog?.substances.filter((substance) => !substance.archived) ?? [];
}

export function currentSubstance() {
  return app.catalog?.substances.find((substance) => substance.id === app.substanceId) ?? null;
}

export async function cycleSubstance() {
  const substances = activeSubstances();
  if (substances.length < 2) return;
  const at = substances.findIndex((substance) => substance.id === app.substanceId);
  app.substanceId = substances[(at + 1) % substances.length].id;
  await refresh();
}

/** Switching to a named substance, as the chart's legend does. */
export async function pickSubstance(substanceId: string) {
  if (substanceId === app.substanceId) return;
  app.substanceId = substanceId;
  await refresh();
}

/** The products that contain the current substance and are still offered. */
export function productsFor(substanceId: string | null): Product[] {
  if (!substanceId) return [];
  return (app.catalog?.products ?? []).filter(
    (product) =>
      !product.archived && product.components.some((component) => component.substance_id === substanceId),
  );
}

/** The product and size a logged dose refers to, for a dose that is
 *  still in the queue and so has no row from the server to describe it. */
export function variantById(variantId: string): { product: Product; variant: Variant } | null {
  for (const product of app.catalog?.products ?? []) {
    const variant = product.variants.find((candidate) => candidate.id === variantId);
    if (variant) return { product, variant };
  }
  return null;
}

export function variantsOf(product: Product | null): Variant[] {
  return product?.variants.filter((variant) => !variant.archived) ?? [];
}

/** What the log button will log: the remembered choice if it is still
 *  offered, otherwise the first thing that is. */
export function currentChoice(): { product: Product; variant: Variant } | null {
  const substanceId = app.substanceId;
  if (!substanceId) return null;
  const products = productsFor(substanceId);
  if (products.length === 0) return null;

  const remembered = app.choices[substanceId];
  const product = products.find((candidate) => candidate.id === remembered?.productId) ?? products[0];
  const variants = variantsOf(product);
  if (variants.length === 0) return null;
  const variant = variants.find((candidate) => candidate.id === remembered?.variantId) ?? variants[0];
  return { product, variant };
}

export function choose(productId: string, variantId: string) {
  if (app.substanceId) rememberChoice(app.substanceId, { productId, variantId });
}

export async function logDose() {
  const choice = currentChoice();
  if (!choice) return;

  // Our id, and the moment as this device sees it. Both travel with the
  // dose, so a replay after a lost answer is recognised, not duplicated.
  const dose = {
    id: crypto.randomUUID(),
    variant_id: choice.variant.id,
    taken_at: new Date().toISOString(),
  };

  app.justLogged = true;
  setTimeout(() => (app.justLogged = false), 600);

  // The queue first, then the network. A tap that reached this line is
  // logged, whatever the connection or the session is doing.
  await enqueue({ kind: "log", dose });
  app.pending = await pendingDoses();
  await sync();
  await refresh();
}

export function dismissError() {
  app.error = null;
}

/** A top-level navigation, not a fetch: the session cookie has to come
 *  back with the browser. */
export function signIn() {
  window.location.href = "/auth/login";
}

/** Keeps the snapshot from going stale while the page sits open, and
 *  gives the queue its chances to drain: coming back to the foreground
 *  and hearing that the network is back are both moments worth a try. */
export function startSyncing() {
  const tick = () => {
    if (document.visibilityState !== "visible") return;
    void sync().then(refresh);
  };
  // Losing the connection is worth showing at once, rather than at the
  // next request that fails.
  const lost = () => (app.offline = true);

  const timer = setInterval(tick, 60_000);
  document.addEventListener("visibilitychange", tick);
  window.addEventListener("online", tick);
  window.addEventListener("offline", lost);
  return () => {
    clearInterval(timer);
    document.removeEventListener("visibilitychange", tick);
    window.removeEventListener("online", tick);
    window.removeEventListener("offline", lost);
  };
}
