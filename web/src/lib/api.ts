// Every request to the server, and the shapes it answers with.
//
// The server owns the model and every aggregate: nothing here calculates a
// level, a total or a count. What it does do is send the browser's time
// zone, so the server knows when the user's day begins.

export type Unit = "ug" | "mg" | "g";

export type Substance = {
  id: string;
  name: string;
  color: string;
  display_unit: Unit;
  elimination_model: string;
  half_life_minutes: number | null;
  vd_l_per_kg: number;
  ec50_ng_per_ml: number;
  hill_coefficient: number;
  archived: boolean;
};

export type Component = {
  substance_id: string;
  absorption_model: "zero_order" | "first_order";
  absorption_minutes: number;
  bioavailability: number;
};

export type Amount = { substance_id: string; amount_mg: number };

export type Variant = {
  id: string;
  name: string;
  sort_order: number;
  archived: boolean;
  amounts: Amount[];
};

export type Product = {
  id: string;
  name: string;
  archived: boolean;
  components: Component[];
  variants: Variant[];
};

export type Catalog = { substances: Substance[]; products: Product[] };

/** One dose, where the chart draws its tick. `large` is the server's
 *  comparison against the median dose in the window, not ours. */
export type Mark = { at: string; large: boolean };

export type SubstanceSeries = {
  substance_id: string;
  amount_mg: number[];
  concentration_ng_per_ml: (number | null)[];
  effect_percent: (number | null)[];
  marks: Mark[];
};

export type Series = {
  from: string;
  to: string;
  step_minutes: number;
  substances: SubstanceSeries[];
};

export type Snapshot = {
  generated_at: string;
  substance_id: string;
  amount_mg: number;
  concentration_ng_per_ml: number | null;
  effect_percent: number | null;
  trend: "rising" | "clearing";
  today: { doses: number; total_mg: number };
  last_dose_at: string | null;
  series: Series;
};

export type Dose = {
  id: string;
  taken_at: string;
  received_at: string;
  product_id: string;
  product_name: string;
  variant_id: string;
  variant_name: string;
  amounts: Amount[];
};

export type Weight = { id: string; measured_at: string; kg: number };

/** A request that failed. The two the caller doesn't treat as errors are
 *  `unreachable` and `signedOut`: both mean offline, and logging carries
 *  on regardless of either. */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
  }

  /** Status 0: the request never got an answer at all. */
  get unreachable() {
    return this.status === 0;
  }

  get signedOut() {
    return this.status === 401;
  }
}

const timezone = Intl.DateTimeFormat().resolvedOptions().timeZone;

async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
  let response: Response;
  try {
    response = await fetch(path, {
      method,
      headers: {
        "X-Timezone": timezone,
        ...(body === undefined ? {} : { "Content-Type": "application/json" }),
      },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch (cause) {
    // No network at all, which is not the same as a refusal.
    throw new ApiError(0, cause instanceof Error ? cause.message : "the network is unreachable");
  }

  if (response.status === 204) return undefined as T;

  // Every response from the API is JSON, errors included, so this is safe
  // to parse before looking at the status.
  const payload = await response.json().catch(() => null);
  if (!response.ok) {
    const message = (payload as { message?: string } | null)?.message ?? response.statusText;
    throw new ApiError(response.status, message);
  }
  return payload as T;
}

export const api = {
  catalog: () => request<Catalog>("GET", "/api/catalog"),

  /** Omit the substance and the server answers for whichever was taken
   *  last, which is what a cold start wants. */
  snapshot: (substance?: string) =>
    request<Snapshot>("GET", substance ? `/api/snapshot?substance=${substance}` : "/api/snapshot"),

  doses: (limit = 50, before?: string) => {
    const query = new URLSearchParams({ limit: String(limit) });
    if (before) query.set("before", before);
    return request<Dose[]>("GET", `/api/doses?${query}`);
  },

  /** The id is ours, which is what makes a replay of this safe. */
  logDose: (dose: { id: string; variant_id: string; taken_at: string }) =>
    request<Dose>("POST", "/api/doses", dose),
  correctDose: (id: string, taken_at: string) => request<Dose>("PATCH", `/api/doses/${id}`, { taken_at }),
  deleteDose: (id: string) => request<void>("DELETE", `/api/doses/${id}`),

  weights: () => request<Weight[]>("GET", "/api/weights"),
  addWeight: (measured_at: string, kg: number) => request<Weight>("POST", "/api/weights", { measured_at, kg }),
  deleteWeight: (id: string) => request<void>("DELETE", `/api/weights/${id}`),

  addSubstance: (substance: Partial<Substance>) => request<Substance>("POST", "/api/substances", substance),
  editSubstance: (id: string, edit: Partial<Substance>) =>
    request<Substance>("PATCH", `/api/substances/${id}`, edit),
  addProduct: (product: { name: string; components: Component[] }) =>
    request<Product>("POST", "/api/products", product),
  editProduct: (id: string, edit: { name?: string; archived?: boolean; components?: Component[] }) =>
    request<Product>("PATCH", `/api/products/${id}`, edit),
  addVariant: (variant: { product_id: string; name: string; amounts: Amount[]; sort_order?: number }) =>
    request<Variant>("POST", "/api/variants", variant),
  editVariant: (
    id: string,
    edit: { name?: string; sort_order?: number; archived?: boolean; amounts?: Amount[] },
  ) => request<Variant>("PATCH", `/api/variants/${id}`, edit),
};
