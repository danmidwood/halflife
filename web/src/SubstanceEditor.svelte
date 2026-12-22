<script lang="ts">
  // One substance: its labels, the parameters the model needs, and the
  // products it is taken as.
  //
  // Half-lives are typed in hours because that is how they are quoted;
  // the server stores minutes. That conversion is the only arithmetic
  // here, and it is a unit, not a calculation.

  import ProductEditor from "./ProductEditor.svelte";
  import type { Product, Substance, Unit } from "./lib/api";
  import { amountLabel, toMg } from "./lib/format";
  import { addProduct, addSubstance, addVariant, editProduct, editSubstance } from "./lib/store.svelte";

  type Props = {
    /** Null while a new substance is being filled in. */
    substance: Substance | null;
    substances: Substance[];
    products: Product[];
    oncreated: (id: string) => void;
  };
  let { substance, substances, products, oncreated }: Props = $props();

  /** The spec's palette: six colours that stay apart from each other on
   *  the chart and on the log button. */
  const PALETTE = ["#3fd9a4", "#f5a623", "#6fa8ff", "#e0685c", "#c98bff", "#5ed4e0"];
  const UNITS: Unit[] = ["ug", "mg", "g"];

  let draft = $state(copy());
  let saving = $state(false);

  function copy() {
    return {
      name: substance?.name ?? "",
      color: substance?.color ?? PALETTE[0],
      display_unit: substance?.display_unit ?? ("mg" as Unit),
      half_life_hours: (substance?.half_life_minutes ?? 120) / 60,
      vd_l_per_kg: substance?.vd_l_per_kg ?? 2.5,
      ec50_ng_per_ml: substance?.ec50_ng_per_ml ?? 10,
    };
  }

  const ready = $derived(draft.name.trim() !== "" && draft.half_life_hours > 0);

  async function save() {
    saving = true;
    const edit = {
      name: draft.name.trim(),
      color: draft.color,
      display_unit: draft.display_unit,
      half_life_minutes: Math.round(draft.half_life_hours * 60),
      vd_l_per_kg: draft.vd_l_per_kg,
      ec50_ng_per_ml: draft.ec50_ng_per_ml,
    };
    if (substance) {
      await editSubstance(substance.id, edit);
    } else {
      const added = await addSubstance({ ...edit, elimination_model: "first_order" });
      if (added) oncreated(added.id);
    }
    saving = false;
  }

  /** A product with nothing to log would leave the main page with a
   *  button it can't press, so a new one arrives with one size in it. */
  async function addAProduct() {
    if (!substance) return;
    const product = await addProduct({
      name: "New product",
      components: [
        {
          substance_id: substance.id,
          absorption_model: "first_order",
          absorption_minutes: 30,
          bioavailability: 1,
        },
      ],
    });
    if (!product) return;
    const mg = toMg(1, substance.display_unit);
    await addVariant({
      product_id: product.id,
      name: amountLabel(mg, substance.display_unit),
      amounts: [{ substance_id: substance.id, amount_mg: mg }],
    });
  }

  const offered = $derived(products.filter((product) => !product.archived));
  const archived = $derived(products.filter((product) => product.archived));
</script>

<div class="editor tile">
  <label class="field">
    Name
    <input bind:value={draft.name} />
  </label>

  <div class="field">
    Colour
    <div class="swatches">
      {#each PALETTE as colour (colour)}
        <button
          class={["swatch", { on: draft.color === colour }]}
          style:background={colour}
          onclick={() => (draft.color = colour)}
          aria-label="Colour {colour}"
        ></button>
      {/each}
    </div>
  </div>

  <div class="field">
    Shown in
    <div class="chips">
      {#each UNITS as unit (unit)}
        <button
          class={["chip", { on: draft.display_unit === unit }]}
          onclick={() => (draft.display_unit = unit)}
        >
          {unit}
        </button>
      {/each}
    </div>
  </div>

  <label class="field">
    Half-life, in hours
    <input type="number" min="0.1" max="168" step="0.05" bind:value={draft.half_life_hours} />
  </label>

  <label class="field">
    Spreads through, litres per kg
    <input type="number" min="0.1" max="8" step="0.1" bind:value={draft.vd_l_per_kg} />
  </label>

  <label class="field">
    Half the effect at, ng/mL
    <input type="number" min="0.1" max="10000" step="0.1" bind:value={draft.ec50_ng_per_ml} />
  </label>

  <div class="actions">
    {#if substance}
      <button
        class="quiet"
        onclick={() => editSubstance(substance.id, { archived: !substance.archived })}
      >
        {substance.archived ? "Restore" : "Archive"}
      </button>
    {/if}
    <button class="save" disabled={!ready || saving} onclick={save}>
      {substance ? "Save" : "Add substance"}
    </button>
  </div>
</div>

{#if substance}
  <h2>Taken as</h2>

  {#each offered as product (product.id)}
    <ProductEditor {product} {substances} />
  {/each}

  {#each archived as product (product.id)}
    <div class="gone tile">
      <span>{product.name}</span>
      <button class="quiet" onclick={() => editProduct(product.id, { archived: false })}>Restore</button>
    </div>
  {/each}

  <button class="add" onclick={addAProduct}>Add a product</button>
{/if}

<style>
  .editor {
    display: flex;
    flex-direction: column;
    gap: var(--gap);
    padding: 14px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 13px;
    color: var(--ink-soft);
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

  .swatches {
    display: flex;
    gap: 8px;
  }

  .swatch {
    width: 28px;
    height: 28px;
    border-radius: 50%;
    border: 2px solid transparent;
  }

  .swatch.on {
    border-color: var(--ink);
  }

  .chips {
    display: flex;
    gap: 6px;
  }

  .chip {
    padding: 6px 14px;
    border-radius: 999px;
    border: 1px solid var(--hairline);
    font-size: 14px;
    color: var(--ink-soft);
  }

  .chip.on {
    border-color: var(--accent);
    color: var(--accent);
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

  h2 {
    font-size: 15px;
    font-weight: 600;
    color: var(--ink-soft);
    margin: 4px 0 0;
  }

  .gone {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 10px 14px;
    color: var(--ink-faint);
  }

  .add {
    align-self: flex-start;
    padding: 8px 16px;
    border-radius: 999px;
    background: var(--tile);
    color: var(--ink-soft);
    font-size: 14px;
  }
</style>
