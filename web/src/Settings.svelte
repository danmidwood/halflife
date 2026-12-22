<script lang="ts">
  // Settings: body weight, and the catalog.
  //
  // Everything here feeds the model, so every change is sent to the
  // server and the page's numbers are read back from it afterwards.

  import SubstanceEditor from "./SubstanceEditor.svelte";
  import { dateTime } from "./lib/format";
  import { addWeight, app, removeWeight, showMain, stale } from "./lib/store.svelte";

  /** Which substance is open, or "new" while one is being added. */
  let open = $state<string | "new" | null>(app.substanceId);

  const substances = $derived(app.catalog?.substances ?? []);
  const chosen = $derived(substances.find((substance) => substance.id === open) ?? null);
  const products = $derived(
    (app.catalog?.products ?? []).filter((product) =>
      product.components.some((component) => component.substance_id === chosen?.id),
    ),
  );

  /** Newest first: the weight you are likely to be correcting. */
  const weights = $derived([...app.weights].reverse());

  function localTime(at: Date): string {
    const pad = (part: number) => String(part).padStart(2, "0");
    return `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())}T${pad(at.getHours())}:${pad(at.getMinutes())}`;
  }

  let when = $state(localTime(new Date()));
  let kg = $state<number | null>(null);

  async function record() {
    if (kg === null || !Number.isFinite(kg)) return;
    await addWeight(new Date(when).toISOString(), kg);
    kg = null;
  }
</script>

<header>
  <button class="back" onclick={showMain} aria-label="Back">‹</button>
  <h1>Settings</h1>
</header>

{#if stale()}
  <!-- Logging works offline; this doesn't. A model parameter has to be
       agreed with the server, because the server is what uses it. -->
  <p class="warning tile">
    {app.signedOut ? "Signed out" : "Offline"}, so nothing here can be saved yet. Doses are still
    logged.
  </p>
{/if}

<section>
  <h2>Weight</h2>
  <p class="hint">
    Weight between two entries is interpolated, so adding one changes what the past looked like
    as well.
  </p>

  <div class="add tile">
    <label>
      Measured at
      <input type="datetime-local" bind:value={when} />
    </label>
    <label>
      Kilograms
      <input type="number" min="40" max="150" step="0.1" bind:value={kg} placeholder="78.0" />
    </label>
    <button class="save" disabled={kg === null} onclick={record}>Add</button>
  </div>

  {#if weights.length > 0}
    <ul>
      {#each weights as weight (weight.id)}
        <li class="tile">
          <span class="when">{dateTime(weight.measured_at)}</span>
          <span class="kg">{weight.kg.toFixed(1)} kg</span>
          <button class="quiet" onclick={() => removeWeight(weight.id)} aria-label="Remove">✕</button>
        </li>
      {/each}
    </ul>
  {:else}
    <p class="hint">
      Nothing recorded yet. Without a weight the app can show amounts, but not concentrations.
    </p>
  {/if}
</section>

<section>
  <h2>Substances</h2>

  <div class="chips">
    {#each substances as substance (substance.id)}
      <button
        class={["chip", { on: open === substance.id, gone: substance.archived }]}
        onclick={() => (open = substance.id)}
      >
        <span class="dot" style:background={substance.color}></span>
        {substance.name}
      </button>
    {/each}
    <button class={["chip", { on: open === "new" }]} onclick={() => (open = "new")}>+ New</button>
  </div>

  <!-- Keyed, so moving to another substance starts its editor afresh
       rather than leaving the last one's half-typed values in the
       fields. -->
  {#key open}
    {#if open === "new"}
      <SubstanceEditor substance={null} {substances} products={[]} oncreated={(id) => (open = id)} />
    {:else if chosen}
      <SubstanceEditor substance={chosen} {substances} {products} oncreated={(id) => (open = id)} />
    {/if}
  {/key}
</section>

<style>
  header {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 4px var(--page) var(--gap);
  }

  h1 {
    font-size: 19px;
    font-weight: 600;
    margin: 0;
  }

  .back {
    font-size: 30px;
    line-height: 1;
    width: 32px;
    color: var(--ink-soft);
  }

  section {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 0 var(--page) var(--gap);
  }

  h2 {
    font-size: 13px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--ink-soft);
    margin: var(--gap) 0 0;
  }

  .warning {
    margin: 0 var(--page) var(--gap);
    padding: 10px 14px;
    font-size: 13px;
    color: var(--ink-soft);
  }

  .hint {
    margin: 0;
    font-size: 13px;
    color: var(--ink-faint);
  }

  .add {
    display: flex;
    align-items: flex-end;
    gap: 8px;
    padding: 12px;
    flex-wrap: wrap;
  }

  label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 13px;
    color: var(--ink-soft);
    flex: 1;
    min-width: 140px;
  }

  input {
    font: inherit;
    font-size: 15px;
    color: var(--ink);
    background: var(--bg);
    border: 1px solid var(--hairline);
    border-radius: 10px;
    padding: 7px 10px;
    width: 100%;
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  li {
    display: flex;
    align-items: center;
    gap: var(--gap);
    padding: 10px 14px;
  }

  .when {
    flex: 1;
    font-size: 14px;
    color: var(--ink-soft);
  }

  .kg {
    font-size: 15px;
    font-variant-numeric: tabular-nums;
  }

  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .chip {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 12px;
    border-radius: 999px;
    border: 1px solid var(--hairline);
    font-size: 14px;
    color: var(--ink-soft);
  }

  .chip.on {
    border-color: var(--accent);
    color: var(--ink);
  }

  .chip.gone {
    opacity: 0.5;
  }

  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }

  .save {
    padding: 8px 16px;
    border-radius: 999px;
    background: var(--accent);
    color: #0b0d0c;
    font-size: 15px;
    font-weight: 600;
  }

  .save:disabled {
    opacity: 0.4;
  }

  .quiet {
    color: var(--ink-faint);
    font-size: 15px;
    padding: 4px;
  }
</style>
