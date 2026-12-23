<script lang="ts">
  import Chart from "./Chart.svelte";
  import DoseSheet from "./DoseSheet.svelte";
  import { ago, caption, headline, nextView, shade, since, unitLabel, fromMg } from "./lib/format";
  import {
    app,
    currentChoice,
    currentSubstance,
    cycleSubstance,
    logDose,
    pickSubstance,
    showDoses,
    showSettings,
    stale,
  } from "./lib/store.svelte";

  let sheetOpen = $state(false);

  const substance = $derived(currentSubstance());
  const choice = $derived(currentChoice());
  const colour = $derived(substance?.color ?? "#4fd1a5");

  // Which of the three numbers the header is showing.
  const value = $derived.by(() => {
    const snapshot = app.snapshot;
    if (!snapshot) return null;
    if (app.view === "amount") return snapshot.amount_mg;
    if (app.view === "effect") return snapshot.effect_percent;
    return snapshot.concentration_ng_per_ml;
  });

  const shown = $derived(headline(value, app.view, substance?.display_unit ?? "mg"));

  // Recomputed every minute by the ticking clock, so "41m" stays honest
  // between refreshes.
  let now = $state(new Date());
  $effect(() => {
    const timer = setInterval(() => (now = new Date()), 30_000);
    return () => clearInterval(timer);
  });
</script>

<!-- Dimmed together while the reading is a kept one: the log button
     below stays bright, because logging works offline. -->
<div class={["shown", { dimmed: stale() }]}>
  <header>
    <div class="top">
      <p class="caption">{caption(app.view)}</p>

      <div class="corners">
        <!-- The way to a mistake: a dose logged twice, or at the wrong time. -->
        <button class="corner" onclick={showDoses} aria-label="Recent doses">
          <svg viewBox="0 0 20 20" width="19" height="19" aria-hidden="true">
            <g fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round">
              <path d="M3 5h14M3 10h14M3 15h9" />
            </g>
          </svg>
        </button>

        <button class="corner" onclick={showSettings} aria-label="Settings">
          <svg viewBox="0 0 20 20" width="19" height="19" aria-hidden="true">
            <g fill="none" stroke="currentColor" stroke-width="1.5">
              <circle cx="10" cy="10" r="2.6" />
              <path
                d="M10 2.2v1.6M10 16.2v1.6M17.8 10h-1.6M3.8 10H2.2M15.5 4.5l-1.1 1.1M5.6 14.4l-1.1 1.1M15.5 15.5l-1.1-1.1M5.6 5.6L4.5 4.5"
                stroke-linecap="round"
              />
            </g>
          </svg>
        </button>
      </div>
    </div>

    {#if stale() && app.snapshot}
      <!-- The numbers below are the last ones the server worked out, so the
           page says so rather than letting them pass for current. -->
      <p class="aged">
        {app.signedOut ? "Signed out" : "Offline"} · updated {ago(app.snapshot.generated_at, now)}
        {#if app.pending.length > 0}
          · {app.pending.length} waiting to send
        {/if}
      </p>
    {/if}

    <div class="headline">
      <button
        class="value"
        onclick={() => (app.view = nextView(app.view))}
        aria-label="Show the next unit"
      >
        {shown}
        <span class="unit">{unitLabel(app.view, substance?.display_unit ?? "mg")}</span>
      </button>

      {#if app.snapshot}
        <span class="pill trend">
          <span class="dot" style:background={colour}></span>
          {app.snapshot.trend}
        </span>
      {/if}
    </div>
  </header>

  <!-- Tapping anywhere on the stats moves to the next substance, which is
       how NicTak switched too. -->
  <button
    class="stats"
    onclick={cycleSubstance}
    aria-label="Show the next substance{substance ? `, currently ${substance.name}` : ''}"
  >
    <span class="tile block">
      <span class="stat">
        <span class="caption">Since last</span>
        <span class="figure">{since(app.snapshot?.last_dose_at ?? null, now)}</span>
      </span>
      <span class="stat">
        <span class="caption">Doses</span>
        <span class="figure">{app.snapshot?.today.doses ?? "—"}</span>
      </span>
      <span class="stat">
        <span class="caption">Total</span>
        <span class="figure">
          {app.snapshot
            ? `${fromMg(app.snapshot.today.total_mg, substance?.display_unit ?? "mg").toFixed(1)} ${substance?.display_unit ?? "mg"}`
            : "—"}
        </span>
      </span>
    </span>
  </button>

  {#if app.snapshot && app.catalog}
    <Chart
      series={app.snapshot.series}
      substances={app.catalog.substances}
      substanceId={app.snapshot.substance_id}
      view={app.view}
      onpick={pickSubstance}
    />
  {/if}
</div>

<div class="spacer"></div>

{#if choice}
  <div class="log">
    <button
      class={["button", { pulsing: app.justLogged }]}
      style:background="radial-gradient(circle at 38% 30%, {shade(colour, 0.45)}, {colour} 55%, {shade(
        colour,
        -0.2,
      )})"
      onclick={logDose}
    >
      <span class="amount">{choice.variant.name}</span>
      <span class="form">{choice.product.name}</span>
    </button>

    <button class="pill opener" onclick={() => (sheetOpen = true)}>
      {choice.product.name} · {choice.variant.name} · edit
      <span aria-hidden="true">›</span>
    </button>
  </div>
{:else if substance}
  <p class="nothing">
    {substance.name} has no product to log yet. Add one in settings.
  </p>
{/if}

{#if sheetOpen}
  <DoseSheet onclose={() => (sheetOpen = false)} />
{/if}

<style>
  header {
    padding: 8px var(--page) 0;
  }

  .dimmed {
    opacity: 0.55;
  }

  .aged {
    font-size: 13px;
    color: var(--ink-soft);
    margin: 2px 0 0;
  }

  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--gap);
  }

  .corners {
    display: flex;
    gap: 2px;
  }

  .corner {
    color: var(--ink-soft);
    padding: 4px;
    display: flex;
  }

  .headline {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--gap);
  }

  .value {
    /* One size for every reading. It used to step down for a long number,
       which meant that moving from 9.5 to 5,644.6 changed the height of
       this row and shifted everything below it. 40px is what fits the
       longest reading worth planning for beside the unit and the trend
       pill: eight characters, measured at this width. */
    font-size: 40px;
    font-weight: 600;
    letter-spacing: -0.02em;
    line-height: 1.1;
    font-variant-numeric: tabular-nums;
    text-align: left;
    /* The unit reads as part of the number, so it never wraps away from it. */
    white-space: nowrap;
  }

  .unit {
    font-size: 15px;
    font-weight: 500;
    color: var(--ink-soft);
    margin-left: 4px;
  }

  .trend {
    align-self: center;
    text-transform: lowercase;
    color: var(--ink-soft);
  }

  .stats {
    width: 100%;
    padding: var(--gap) var(--page);
    text-align: left;
  }

  /* One block of three, divided by hairlines rather than by gaps, which
     is how NicTak read: three readings of one substance, not three
     separate things. */
  .block {
    display: grid;
    /* minmax(0, …) and not 1fr: a column that refused to be narrower than
       its figure would widen the whole block past the page. */
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }

  .stat {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 12px 14px;
  }

  .stat + .stat {
    border-left: 1px solid var(--hairline);
  }

  .figure {
    font-size: 17px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    /* "17h 36m" wrapping made the row taller for one substance and not
       the next, which moved everything below it. */
    white-space: nowrap;
  }

  /* Pushes the log button to the bottom of the screen, where a thumb is. */
  .spacer {
    flex: 1;
    min-height: var(--gap);
  }

  .log {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 18px;
    padding-bottom: calc(24px + env(safe-area-inset-bottom));
  }

  .button {
    width: 196px;
    height: 196px;
    border-radius: 50%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 2px;
    color: #0b0d0c;
    transition: transform 120ms ease;
  }

  .button:active {
    transform: scale(0.97);
  }

  .amount {
    font-size: 38px;
    font-weight: 600;
  }

  .form {
    font-size: 14px;
    letter-spacing: 0.12em;
    text-transform: uppercase;
    opacity: 0.72;
  }

  /* One ring expanding out of the button, as confirmation that the tap
     landed, instead of a toast that has to be dismissed. */
  .pulsing::after {
    content: "";
    position: absolute;
    width: 196px;
    height: 196px;
    border-radius: 50%;
    border: 2px solid currentColor;
    animation: pulse 600ms ease-out;
  }

  .button {
    position: relative;
  }

  @keyframes pulse {
    from {
      opacity: 0.5;
      transform: scale(1);
    }
    to {
      opacity: 0;
      transform: scale(1.35);
    }
  }

  .opener {
    color: var(--ink-soft);
  }

  .nothing {
    padding: 0 var(--page) 32px;
    color: var(--ink-soft);
    text-align: center;
  }
</style>
