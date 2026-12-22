<script lang="ts">
  // The recent doses, newest first, for correcting them.
  //
  // This is what replaces NicTak's history page: no chart to keep in step
  // with, just the list a mistaken dose is deleted from and a mistimed one
  // is moved in.

  import type { Dose } from "./lib/api";
  import { amountLabel, doseTime } from "./lib/format";
  import type { LoggedDose } from "./lib/queue";
  import {
    app,
    correctDose,
    loadOlderDoses,
    removeDose,
    showMain,
    stale,
    variantById,
  } from "./lib/store.svelte";

  /** The dose whose row is open, and the time being typed into it. */
  let editing = $state<string | null>(null);
  let when = $state("");
  /** Deleting can't be undone, so it takes a second tap. */
  let confirming = $state<string | null>(null);

  /** Fixed while the screen is open: "Yesterday" shouldn't change under
   *  a finger mid-correction. */
  const now = new Date();

  /** A dose still in the queue, described from the catalog so it reads
   *  like any other row. Nothing here is worked out: the product, the
   *  size and the time are all things this device already wrote down. */
  function unsentRow(unsent: LoggedDose): Dose | null {
    const found = variantById(unsent.variant_id);
    if (!found) return null;
    return {
      id: unsent.id,
      taken_at: unsent.taken_at,
      received_at: unsent.taken_at,
      product_id: found.product.id,
      product_name: found.product.name,
      variant_id: found.variant.id,
      variant_name: found.variant.name,
      amounts: found.variant.amounts,
    };
  }

  const waiting = $derived(new Set(app.pending.map((unsent) => unsent.id)));

  /** The queue and the server's list, in one list in time order. A dose
   *  that has just been accepted can briefly be in both. */
  const rows = $derived(
    [
      ...app.pending.map(unsentRow).filter((dose) => dose !== null),
      ...app.doses.filter((dose) => !waiting.has(dose.id)),
    ].sort((a, b) => b.taken_at.localeCompare(a.taken_at)),
  );

  function open(dose: Dose) {
    confirming = null;
    editing = editing === dose.id ? null : dose.id;
    when = localTime(dose.taken_at);
  }

  /** What `<input type="datetime-local">` reads and writes: local time,
   *  with no zone on the end of it. */
  function localTime(iso: string): string {
    const at = new Date(iso);
    const pad = (part: number) => String(part).padStart(2, "0");
    return `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())}T${pad(at.getHours())}:${pad(at.getMinutes())}`;
  }

  /** The substances in a dose, with what each contributed. The variant's
   *  own name is usually the same thing, but a product with two
   *  substances in it isn't described by one label. */
  function contents(dose: Dose): string {
    return dose.amounts
      .map((amount) => {
        const substance = app.catalog?.substances.find((one) => one.id === amount.substance_id);
        const size = amountLabel(amount.amount_mg, substance?.display_unit ?? "mg");
        return substance ? `${substance.name} ${size}` : size;
      })
      .join(" · ");
  }

  function colours(dose: Dose): string[] {
    return dose.amounts.map(
      (amount) =>
        app.catalog?.substances.find((one) => one.id === amount.substance_id)?.color ?? "#4fd1a5",
    );
  }

  async function save(id: string) {
    await correctDose(id, new Date(when).toISOString());
    editing = null;
  }

  async function remove(id: string) {
    await removeDose(id);
    confirming = null;
    editing = null;
  }
</script>

<header>
  <button class="back" onclick={showMain} aria-label="Back">‹</button>
  <h1>Recent doses</h1>
</header>

{#if stale()}
  <p class="hint">
    {app.signedOut ? "Signed out" : "Offline"}, so this is the list as this device last saw it.
    Corrections and deletions are queued with the doses.
  </p>
{/if}

{#if rows.length === 0}
  <p class="nothing">Nothing logged yet.</p>
{:else}
  <ul>
    {#each rows as dose (dose.id)}
      <li class="tile">
        <button class="row" onclick={() => open(dose)} aria-expanded={editing === dose.id}>
          <span class="dots">
            {#each colours(dose) as colour, index (index)}
              <span class="dot" style:background={colour}></span>
            {/each}
          </span>
          <span class="what">
            <span class="when">
              {doseTime(dose.taken_at, now)}
              {#if waiting.has(dose.id)}
                <span class="unsent">waiting to send</span>
              {/if}
            </span>
            <span class="detail">{dose.product_name} · {contents(dose)}</span>
          </span>
          <span class="chevron" aria-hidden="true">{editing === dose.id ? "⌄" : "›"}</span>
        </button>

        {#if editing === dose.id}
          <div class="editor">
            <label>
              Taken at
              <input type="datetime-local" bind:value={when} />
            </label>
            <div class="actions">
              {#if confirming === dose.id}
                <button class="danger" onclick={() => remove(dose.id)}>Delete it</button>
                <button class="quiet" onclick={() => (confirming = null)}>Keep</button>
              {:else}
                <button class="quiet danger" onclick={() => (confirming = dose.id)}>Delete</button>
                <button class="save" onclick={() => save(dose.id)}>Save</button>
              {/if}
            </div>
          </div>
        {/if}
      </li>
    {/each}
  </ul>

  {#if app.olderDoses}
    <button class="more" onclick={loadOlderDoses}>Show older</button>
  {/if}
{/if}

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

  ul {
    list-style: none;
    margin: 0;
    padding: 0 var(--page);
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 11px 14px;
    text-align: left;
  }

  .dots {
    display: flex;
    gap: 3px;
    flex: none;
  }

  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }

  .what {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
  }

  .when {
    font-size: 15px;
    font-variant-numeric: tabular-nums;
  }

  /* A dose logged while offline reads as logged, because it is: the
     only thing still to happen is the telling. */
  .unsent {
    font-size: 11px;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--ink-faint);
    margin-left: 6px;
  }

  .detail {
    font-size: 13px;
    color: var(--ink-soft);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .chevron {
    color: var(--ink-faint);
    flex: none;
  }

  .editor {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 0 14px 14px;
  }

  /* Stacked, because a date and time field is as wide as a phone and
     leaves a label beside it nowhere to go. */
  label {
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 13px;
    color: var(--ink-soft);
  }

  input {
    font: inherit;
    font-size: 15px;
    width: 100%;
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

  .actions button {
    padding: 8px 16px;
    border-radius: 999px;
    font-size: 15px;
    font-weight: 600;
    background: var(--accent);
    color: #0b0d0c;
  }

  .quiet {
    background: none;
    color: var(--ink-soft);
    font-weight: 500;
  }

  .danger {
    background: var(--error);
    color: #0b0d0c;
  }

  .quiet.danger {
    background: none;
    color: var(--error);
  }

  .more {
    align-self: center;
    margin: var(--gap) auto;
    padding: 8px 18px;
    border-radius: 999px;
    background: var(--tile);
    color: var(--ink-soft);
    font-size: 14px;
  }

  .nothing,
  .hint {
    padding: 0 var(--page);
    color: var(--ink-soft);
  }

  .hint {
    font-size: 13px;
    margin: 0 0 var(--gap);
  }
</style>
