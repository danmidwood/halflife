<script lang="ts">
  // One product: what it is called, how the body takes it up, and the
  // sizes it comes in.
  //
  // "Product" is deliberately vague, because the app doesn't care what
  // kind of thing it is. What it needs to know is the shape of the
  // absorption and how much of a dose arrives at all.

  import SizesEditor from "./SizesEditor.svelte";
  import type { Component, Product, Substance } from "./lib/api";
  import { duration } from "./lib/format";
  import { editProduct } from "./lib/store.svelte";

  type Props = { product: Product; substances: Substance[] };
  let { product, substances }: Props = $props();

  /** The edit in progress. Nothing is sent until Save, so a half-typed
   *  half-life never reaches the model. */
  let draft = $state(copy());
  let saving = $state(false);

  function copy() {
    return {
      name: product.name,
      components: product.components.map((component) => ({ ...component })),
    };
  }

  const changed = $derived(JSON.stringify(draft) !== JSON.stringify(copy()));

  /** The slider moves in even steps along a logarithmic scale: five
   *  minutes and five hours both have to be easy to land on. */
  const SHORTEST = 5;
  const LONGEST = 1440;
  const STEPS = 1000;

  function fromSlider(position: number): number {
    return snap(SHORTEST * (LONGEST / SHORTEST) ** (position / STEPS));
  }

  function toSlider(minutes: number): number {
    return Math.round((Math.log(minutes / SHORTEST) / Math.log(LONGEST / SHORTEST)) * STEPS);
  }

  /** Rounded to something a person would actually say: five minutes early
   *  on, quarter hours by an hour, half hours past six. */
  function snap(minutes: number): number {
    const step = minutes < 60 ? 5 : minutes < 360 ? 15 : 30;
    return Math.min(LONGEST, Math.max(SHORTEST, Math.round(minutes / step) * step));
  }

  function set(substanceId: string, change: Partial<Component>) {
    draft.components = draft.components.map((component) =>
      component.substance_id === substanceId ? { ...component, ...change } : component,
    );
  }

  function nameOf(substanceId: string): string {
    return substances.find((one) => one.id === substanceId)?.name ?? "this substance";
  }

  async function save() {
    saving = true;
    await editProduct(product.id, { name: draft.name, components: draft.components });
    saving = false;
  }
</script>

<div class="product tile">
  <div class="head">
    <input class="title" bind:value={draft.name} aria-label="Product name" />
    <button class="quiet" onclick={() => editProduct(product.id, { archived: true })}>Archive</button>
  </div>

  {#each draft.components as component (component.substance_id)}
    <div class="component">
      {#if draft.components.length > 1}
        <p class="which">{nameOf(component.substance_id)}</p>
      {/if}

      <div class="chips">
        <button
          class={["chip", { on: component.absorption_model === "zero_order" }]}
          onclick={() => set(component.substance_id, { absorption_model: "zero_order" })}
        >
          Released evenly
        </button>
        <button
          class={["chip", { on: component.absorption_model === "first_order" }]}
          onclick={() => set(component.substance_id, { absorption_model: "first_order" })}
        >
          Rises to a peak
        </button>
      </div>

      <label>
        <span>
          {component.absorption_model === "zero_order" ? "Released over" : "Time to peak"}
          <strong>{duration(component.absorption_minutes)}</strong>
        </span>
        <input
          type="range"
          min="0"
          max={STEPS}
          value={toSlider(component.absorption_minutes)}
          oninput={(event) =>
            set(component.substance_id, {
              absorption_minutes: fromSlider(Number(event.currentTarget.value)),
            })}
        />
      </label>

      <label>
        <span>
          Reaches the blood
          <strong>{Math.round(component.bioavailability * 100)}%</strong>
        </span>
        <input
          type="range"
          min="0.05"
          max="1"
          step="0.05"
          value={component.bioavailability}
          oninput={(event) =>
            set(component.substance_id, { bioavailability: Number(event.currentTarget.value) })}
        />
      </label>
    </div>
  {/each}

  <SizesEditor {product} {substances} />

  <div class="actions">
    <button class="save" disabled={!changed || saving} onclick={save}>Save</button>
  </div>
</div>

<style>
  .product {
    display: flex;
    flex-direction: column;
    gap: var(--gap);
    padding: 14px;
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--gap);
  }

  .title {
    flex: 1;
    min-width: 0;
    font-size: 16px;
    font-weight: 600;
  }

  .component {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .which {
    margin: 0;
    font-size: 13px;
    color: var(--ink-soft);
  }

  .chips {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }

  .chip {
    padding: 6px 12px;
    border-radius: 999px;
    border: 1px solid var(--hairline);
    font-size: 14px;
    color: var(--ink-soft);
  }

  .chip.on {
    border-color: var(--accent);
    color: var(--accent);
  }

  label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 13px;
    color: var(--ink-soft);
  }

  strong {
    color: var(--ink);
    font-weight: 600;
    margin-left: 4px;
  }

  input[type="range"] {
    width: 100%;
    accent-color: var(--accent);
  }

  input:not([type="range"]) {
    font: inherit;
    color: var(--ink);
    background: var(--bg);
    border: 1px solid var(--hairline);
    border-radius: 10px;
    padding: 7px 10px;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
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
    padding: 7px 12px;
    border-radius: 999px;
    color: var(--ink-soft);
    font-size: 14px;
  }
</style>
