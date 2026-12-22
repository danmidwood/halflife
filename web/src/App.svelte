<script lang="ts">
  import Doses from "./Doses.svelte";
  import Main from "./Main.svelte";
  import Settings from "./Settings.svelte";
  import { app, dismissError, load, signIn, startRefreshing } from "./lib/store.svelte";

  $effect(() => {
    void load();
    return startRefreshing();
  });

  const empty = $derived(app.catalog !== null && app.catalog.substances.length === 0);
</script>

<main>
  {#if app.loading}
    <p class="middle">Loading…</p>
  {:else if empty}
    <!-- A new account starts with nothing: this is a setup screen, not a
         failure. -->
    <div class="middle">
      <h1>Nothing tracked yet</h1>
      <p>Add a substance and something to take it as, and the log button appears here.</p>
    </div>
  {:else if app.screen === "doses"}
    <Doses />
  {:else if app.screen === "settings"}
    <Settings />
  {:else}
    <Main />
  {/if}
</main>

{#if app.signedOut}
  <!-- Never a modal, and never over the log button: an expired session is
       treated as being offline, and logging has to carry on regardless. -->
  <div class="banner">
    <span>Signed out. Doses are still logged on this device.</span>
    <button onclick={signIn}>Sign in</button>
  </div>
{/if}

{#if app.error}
  <div class="banner error" role="alert">
    <span>{app.error}</span>
    <button onclick={dismissError} aria-label="Dismiss">✕</button>
  </div>
{/if}

<style>
  main {
    min-height: 100dvh;
    display: flex;
    flex-direction: column;
    padding-top: env(safe-area-inset-top);
  }

  .middle {
    margin: auto;
    padding: var(--page);
    text-align: center;
    color: var(--ink-soft);
    max-width: 30ch;
  }

  h1 {
    font-size: 21px;
    color: var(--ink);
  }

  .banner {
    position: fixed;
    left: var(--gap);
    right: var(--gap);
    top: calc(var(--gap) + env(safe-area-inset-top));
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--gap);
    padding: 11px 14px;
    border-radius: var(--radius);
    background: var(--sheet);
    border: 1px solid var(--hairline);
    font-size: 14px;
  }

  .banner button {
    color: var(--accent);
    font-weight: 600;
    flex: none;
  }

  .error {
    border-color: var(--error);
  }

  .error button {
    color: var(--error);
  }
</style>
