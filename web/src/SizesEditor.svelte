<script lang="ts">
  // The sizes a product comes in, which are its variants.
  //
  // A product with one substance in it is the common case and gets the
  // quick way: a comma-separated list, the way you would say it out loud.
  // A product with several can't be described that way — "2 and 100" of
  // what? — so those are edited a row at a time.

  import type { Amount, Product, Substance } from "./lib/api";
  import { amountLabel, fromMg, toMg } from "./lib/format";
  import { addVariant, editVariant } from "./lib/store.svelte";

  type Props = { product: Product; substances: Substance[] };
  let { product, substances }: Props = $props();

  const contents = $derived(
    product.components
      .map((component) => substances.find((one) => one.id === component.substance_id))
      .filter((one): one is Substance => one !== undefined),
  );
  const only = $derived(contents.length === 1 ? contents[0] : null);
  const offered = $derived(product.variants.filter((variant) => !variant.archived));

  /** What the list field holds while it is being edited. Null means it is
   *  still showing what the server has. */
  let typed = $state<string | null>(null);
  let saving = $state(false);

  const written = $derived(
    typed ??
      offered
        .map((variant) => fromMg(variant.amounts[0]?.amount_mg ?? 0, only?.display_unit ?? "mg"))
        .join(", "),
  );

  /** Sizes are matched by what they contain, not by name: two of a
   *  product's sizes can't both be 4 mg of the same substance. */
  function same(amount: number | undefined, mg: number): boolean {
    return amount !== undefined && Math.abs(amount - mg) < 1e-9;
  }

  async function saveList() {
    if (!only) return;
    const wanted = written
      .split(",")
      .map((part) => part.trim())
      .filter((part) => part !== "")
      .map((part) => toMg(Number(part), only.display_unit));
    if (wanted.some((mg) => !Number.isFinite(mg) || mg <= 0)) return;

    saving = true;
    for (const mg of wanted) {
      if (offered.some((variant) => same(variant.amounts[0]?.amount_mg, mg))) continue;
      await addVariant({
        product_id: product.id,
        name: amountLabel(mg, only.display_unit),
        amounts: [{ substance_id: only.id, amount_mg: mg }],
      });
    }
    // Dropped sizes are archived, never deleted: a dose logged years ago
    // still has to be able to say what it was.
    for (const variant of offered) {
      if (wanted.some((mg) => same(variant.amounts[0]?.amount_mg, mg))) continue;
      await editVariant(variant.id, { archived: true });
    }
    saving = false;
    typed = null;
  }

  /** The row editor, for products holding more than one substance. */
  let rows = $state<Record<string, Amount[]>>({});

  function amountsOf(variantId: string): Amount[] {
    const variant = product.variants.find((one) => one.id === variantId);
    return (
      rows[variantId] ??
      contents.map((substance) => ({
        substance_id: substance.id,
        amount_mg:
          variant?.amounts.find((amount) => amount.substance_id === substance.id)?.amount_mg ?? 0,
      }))
    );
  }

  function setAmount(variantId: string, substanceId: string, value: number) {
    rows[variantId] = amountsOf(variantId).map((amount) =>
      amount.substance_id === substanceId ? { ...amount, amount_mg: value } : amount,
    );
  }

  async function saveRow(variantId: string) {
    await editVariant(variantId, { amounts: amountsOf(variantId) });
    delete rows[variantId];
  }

  async function addRow() {
    const amounts = contents.map((substance) => ({ substance_id: substance.id, amount_mg: 1 }));
    await addVariant({ product_id: product.id, name: "New size", amounts });
  }
</script>

<div class="sizes">
  <p class="label">Sizes</p>

  {#if only}
    <div class="list">
      <input
        inputmode="decimal"
        value={written}
        oninput={(event) => (typed = event.currentTarget.value)}
        aria-label="Sizes in {only.display_unit}, separated by commas"
      />
      <span class="unit">{only.display_unit}</span>
      <button class="save" disabled={typed === null || saving} onclick={saveList}>Save</button>
    </div>
    <p class="hint">Separated by commas. A size you take out is archived, not deleted.</p>
  {:else}
    {#each offered as variant (variant.id)}
      <div class="row">
        <span class="name">{variant.name}</span>
        {#each contents as substance (substance.id)}
          <label>
            {substance.name}
            <input
              type="number"
              min="0"
              step="any"
              value={fromMg(
                amountsOf(variant.id).find((amount) => amount.substance_id === substance.id)
                  ?.amount_mg ?? 0,
                substance.display_unit,
              )}
              oninput={(event) =>
                setAmount(
                  variant.id,
                  substance.id,
                  toMg(Number(event.currentTarget.value), substance.display_unit),
                )}
            />
          </label>
        {/each}
        <button class="save" onclick={() => saveRow(variant.id)}>Save</button>
        <button class="quiet" onclick={() => editVariant(variant.id, { archived: true })}>
          Archive
        </button>
      </div>
    {/each}
    <button class="quiet" onclick={addRow}>Add a size</button>
  {/if}
</div>

<style>
  .sizes {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .label {
    margin: 0;
    font-size: 13px;
    color: var(--ink-soft);
  }

  .list,
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .list input {
    flex: 1;
    min-width: 0;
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

  .row input {
    width: 90px;
  }

  label {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    color: var(--ink-soft);
  }

  .name {
    font-size: 14px;
  }

  .unit,
  .hint {
    font-size: 13px;
    color: var(--ink-soft);
    margin: 0;
  }

  .save {
    padding: 7px 14px;
    border-radius: 999px;
    background: var(--accent);
    color: #0b0d0c;
    font-size: 14px;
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
