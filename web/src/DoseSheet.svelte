<script lang="ts">
  // Picking what to log: a row of products, then a row of that product's
  // sizes. Both are chips rather than menus, so a change is one tap.
  import { app, choose, currentChoice, productsFor, variantsOf } from "./lib/store.svelte";

  let { onclose }: { onclose: () => void } = $props();

  const products = $derived(productsFor(app.substanceId));
  const chosen = $derived(currentChoice());
  const product = $derived(chosen?.product ?? products[0] ?? null);
  const variants = $derived(variantsOf(product));

  function pickProduct(id: string) {
    const picked = products.find((candidate) => candidate.id === id);
    const first = variantsOf(picked ?? null)[0];
    if (picked && first) choose(picked.id, first.id);
  }
</script>

<!-- Tapping the dimmed page behind the sheet closes it, as does Escape. -->
<div
  class="scrim"
  role="button"
  tabindex="-1"
  aria-label="Close"
  onclick={onclose}
  onkeydown={(event) => event.key === "Escape" && onclose()}
></div>

<section class="sheet" aria-label="Choose what to log">
  <div class="grabber"></div>

  <h2 class="caption">Product</h2>
  <div class="chips">
    {#each products as candidate (candidate.id)}
      <button
        class={["pill chip", { picked: candidate.id === product?.id }]}
        onclick={() => pickProduct(candidate.id)}
      >
        {candidate.name}
      </button>
    {/each}
  </div>

  <h2 class="caption">Variant</h2>
  <div class="chips">
    {#each variants as variant (variant.id)}
      <button
        class={["pill chip", { picked: variant.id === chosen?.variant.id }]}
        onclick={() => product && choose(product.id, variant.id)}
      >
        {variant.name}
      </button>
    {/each}
  </div>

  <button class="done" onclick={onclose}>Done</button>
</section>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    background: rgb(0 0 0 / 55%);
    border: none;
  }

  .sheet {
    position: fixed;
    left: 0;
    right: 0;
    bottom: 0;
    background: var(--sheet);
    border-radius: 20px 20px 0 0;
    padding: 10px var(--page) calc(20px + env(safe-area-inset-bottom));
    display: flex;
    flex-direction: column;
    gap: 8px;
    animation: rise 180ms ease-out;
  }

  @keyframes rise {
    from {
      transform: translateY(100%);
    }
  }

  .grabber {
    width: 38px;
    height: 4px;
    border-radius: 2px;
    background: var(--ink-faint);
    margin: 2px auto 10px;
  }

  h2 {
    margin: 6px 0 0;
    font-weight: 500;
  }

  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .chip {
    border: 1px solid transparent;
  }

  .picked {
    border-color: var(--accent);
    color: var(--accent);
  }

  .done {
    margin-top: 14px;
    padding: 13px;
    border-radius: var(--radius);
    background: var(--accent);
    color: #0b0d0c;
    font-weight: 600;
  }
</style>
