<script lang="ts">
  // The last day of the level, drawn on a canvas.
  //
  // Nothing here works anything out about the body: the curve, the dose
  // marks and every number in them arrive from the server. What this file
  // decides is where they land in 150 pixels — the scale, the gridlines,
  // the day boundaries — and how dragging pulls the next day into view.

  import type { Series, Substance, SubstanceSeries } from "./lib/api";
  import { alpha, fromMg, type View } from "./lib/format";

  type Props = {
    series: Series;
    substances: Substance[];
    substanceId: string;
    view: View;
    /** The legend in the effect view switches the headline substance. */
    onpick: (substanceId: string) => void;
  };

  let { series, substances, substanceId, view, onpick }: Props = $props();

  const HEIGHT = 150;
  /** The window is always a day wide; dragging moves it, not its width. */
  const SPAN = 24 * 60 * 60_000;
  /** The strip under the plot: dose ticks, then the hour labels. */
  const TICKS = 12;
  const FOOT = 16;
  /** Room at the top for the day labels, above the highest gridline. */
  const HEADROOM = 20;
  /** Room at the right, so the dot on "now" isn't halved by the edge. */
  const MARGIN = 5;

  let frame: HTMLDivElement;
  let canvas: HTMLCanvasElement;
  let width = $state(0);
  /** How far into the future the window has been dragged, in milliseconds,
   *  from nothing to a full day. Springs back to nothing on release. */
  let ahead = $state(0);

  const begins = $derived(new Date(series.from).getTime());
  const stride = $derived(series.step_minutes * 60_000);
  /** The series is centred on the moment the server drew it, so the middle
   *  sample is "now". Taking it from the data means the curve and the
   *  gridlines can't disagree about where now is. */
  const now = $derived(begins + SPAN);

  /** The effect view overlays every substance; the others show the one the
   *  header is reading. */
  const drawn = $derived(
    view === "effect"
      ? series.substances
      : series.substances.filter((one) => one.substance_id === substanceId),
  );

  function substanceOf(id: string): Substance | undefined {
    return substances.find((substance) => substance.id === id);
  }

  /** The substances the effect view has drawn, for its legend. */
  const keys = $derived(
    drawn
      .map((one) => substanceOf(one.substance_id))
      .filter((substance): substance is Substance => substance !== undefined),
  );

  function colourOf(id: string): string {
    return substanceOf(id)?.color ?? "#4fd1a5";
  }

  /** The samples for one substance, in whatever the header is showing. */
  function valuesOf(one: SubstanceSeries): (number | null)[] {
    if (view === "effect") return one.effect_percent;
    if (view === "amount") {
      const unit = substanceOf(one.substance_id)?.display_unit ?? "mg";
      return one.amount_mg.map((mg) => fromMg(mg, unit));
    }
    return one.concentration_ng_per_ml;
  }

  /** 1, 2, 2.5 or 5 times a power of ten: gridlines that read as round
   *  numbers whatever units the substance is in. The step is the largest
   *  round number that still fits under what was asked for, because
   *  rounding the other way can leave a chart with a single line on it. */
  function niceStep(raw: number): number {
    const exponent = Math.floor(Math.log10(raw));
    const base = raw / 10 ** exponent;
    const steps = [1, 2, 2.5, 5, 10];
    return (steps.findLast((candidate) => candidate <= base) ?? 1) * 10 ** exponent;
  }

  /** The ceiling and the gap between gridlines. The headroom keeps the
   *  curve off the top edge, and the floor stops a quiet day from
   *  magnifying a trace into a mountain. */
  function scale(from: number, to: number): { top: number; gap: number } {
    if (view === "effect") return { top: 100, gap: 25 };

    const unit = substanceOf(substanceId)?.display_unit ?? "mg";
    const floor = view === "amount" ? fromMg(1.2, unit) : 10;

    let peak = 0;
    for (const one of drawn) {
      valuesOf(one).forEach((value, index) => {
        const at = begins + index * stride;
        if (value !== null && at >= from && at <= to) peak = Math.max(peak, value);
      });
    }

    const top = Math.max(peak * 1.18, floor);
    return { top, gap: niceStep(top / 3) };
  }

  function gridLabel(value: number, gap: number): string {
    const digits = gap < 1 ? 2 : gap < 10 ? 1 : 0;
    return value.toLocaleString(undefined, { maximumFractionDigits: digits });
  }

  /** Midnight, local time, for every day boundary inside the window. */
  function midnights(from: number, to: number): number[] {
    const first = new Date(from);
    first.setHours(0, 0, 0, 0);
    const found: number[] = [];
    for (let day = first; day.getTime() <= to; day.setDate(day.getDate() + 1)) {
      if (day.getTime() >= from) found.push(day.getTime());
    }
    return found;
  }

  /** What to call the day that starts at this midnight. */
  function dayLabel(at: number): string {
    const midnight = new Date(at);
    midnight.setHours(0, 0, 0, 0);
    const today = new Date(now);
    today.setHours(0, 0, 0, 0);
    const days = Math.round((midnight.getTime() - today.getTime()) / 86_400_000);
    if (days === 0) return "Today";
    if (days === -1) return "Yesterday";
    if (days === 1) return "Tomorrow";
    return midnight.toLocaleDateString(undefined, { weekday: "long", month: "short", day: "numeric" });
  }

  /** "-18hr", "now", "+6hr": the marks along the bottom. */
  function hourLabel(hours: number): string {
    if (hours === 0) return "now";
    return hours > 0 ? `+${hours}hr` : `${hours}hr`;
  }

  function draw() {
    const context = canvas?.getContext("2d");
    if (!context || width === 0) return;

    const ratio = window.devicePixelRatio || 1;
    canvas.width = Math.round(width * ratio);
    canvas.height = Math.round(HEIGHT * ratio);
    context.setTransform(ratio, 0, 0, ratio, 0, 0);
    context.clearRect(0, 0, width, HEIGHT);

    const ink = getComputedStyle(canvas);
    const soft = ink.getPropertyValue("--ink-soft");
    const faint = ink.getPropertyValue("--ink-faint");
    const hairline = ink.getPropertyValue("--hairline");
    context.font = `11px ${ink.fontFamily}`;
    context.textBaseline = "middle";

    const to = now + ahead;
    const from = to - SPAN;
    const { top, gap } = scale(from, to);

    // The gutter is as wide as the widest label it has to hold, so the
    // plot starts right after the numbers however large they get.
    const rows: number[] = [];
    for (let value = gap; value <= top * 1.000001; value += gap) rows.push(value);
    const gutter =
      Math.ceil(Math.max(0, ...rows.map((value) => context.measureText(gridLabel(value, gap)).width))) + 8;

    const floor = HEIGHT - FOOT - TICKS;
    const x = (at: number) => gutter + ((at - from) / SPAN) * (width - gutter - MARGIN);
    const y = (value: number) => floor - (value / top) * (floor - HEADROOM);

    // Gridlines, with their labels in the gutter.
    context.textAlign = "left";
    for (const value of rows) {
      context.strokeStyle = hairline;
      context.lineWidth = 1;
      context.beginPath();
      context.moveTo(gutter, Math.round(y(value)) + 0.5);
      context.lineTo(width - MARGIN, Math.round(y(value)) + 0.5);
      context.stroke();

      context.fillStyle = faint;
      context.fillText(gridLabel(value, gap), 0, y(value));
    }

    // Where one day ends and the next begins, and which day is which.
    context.setLineDash([3, 4]);
    for (const midnight of midnights(from, to)) {
      context.strokeStyle = soft;
      context.beginPath();
      context.moveTo(Math.round(x(midnight)) + 0.5, HEADROOM);
      context.lineTo(Math.round(x(midnight)) + 0.5, floor);
      context.stroke();

      context.fillStyle = faint;
      context.fillText(dayLabel(midnight), x(midnight) + 5, HEADROOM / 2);
    }
    context.setLineDash([]);

    // The day before the first midnight has no line of its own to label.
    const opening = midnights(from, to)[0];
    if (opening !== undefined && opening - from > 60 * 60_000) {
      context.fillStyle = faint;
      context.textAlign = "right";
      context.fillText(dayLabel(from), x(opening) - 5, HEADROOM / 2);
      context.textAlign = "left";
    }

    context.save();
    context.beginPath();
    context.rect(gutter, 0, width - gutter, HEIGHT - FOOT);
    context.clip();

    for (const one of drawn) {
      const colour = colourOf(one.substance_id);
      const values = valuesOf(one);
      const single = drawn.length === 1;

      // Two strokes: what has happened, and what is still to come if the
      // chart has been dragged into the future.
      for (const future of [false, true]) {
        context.beginPath();
        let started = false;
        let last = 0;
        values.forEach((value, index) => {
          const at = begins + index * stride;
          if (value === null || at < from - stride || at > to + stride) return;
          if (future ? at < now : at > now) return;
          if (started) context.lineTo(x(at), y(value));
          else context.moveTo(x(at), y(value));
          started = true;
          last = at;
        });
        if (!started) continue;

        context.strokeStyle = colour;
        context.lineWidth = 2;
        context.lineJoin = "round";
        context.setLineDash(future ? [4, 4] : []);
        context.stroke();
        context.setLineDash([]);

        // One series owns the chart, so it can be filled without hiding
        // anything; several would just muddy each other.
        if (single && !future) {
          const fill = context.createLinearGradient(0, HEADROOM, 0, floor);
          fill.addColorStop(0, alpha(colour, 0.28));
          fill.addColorStop(1, alpha(colour, 0));
          context.lineTo(x(last), floor);
          context.lineTo(x(begins), floor);
          context.closePath();
          context.fillStyle = fill;
          context.fill();
        }
      }

      // A tick for every dose, taller for the larger ones.
      for (const mark of one.marks) {
        const at = new Date(mark.at).getTime();
        if (at < from || at > to) continue;
        context.strokeStyle = alpha(colour, mark.large ? 0.9 : 0.5);
        context.lineWidth = 2;
        context.beginPath();
        context.moveTo(Math.round(x(at)) + 0.5, HEIGHT - FOOT);
        context.lineTo(Math.round(x(at)) + 0.5, HEIGHT - FOOT - (mark.large ? TICKS : TICKS * 0.55));
        context.stroke();
      }

      // Where the level stands at this moment.
      const atNow = valuesOf(one)[Math.round((now - begins) / stride)];
      if (atNow !== null && atNow !== undefined && now >= from && now <= to) {
        context.fillStyle = colour;
        context.beginPath();
        context.arc(x(now), y(atNow), 3.5, 0, Math.PI * 2);
        context.fill();
      }
    }

    context.restore();

    // The hours, every six, against the edge of the plot.
    context.fillStyle = faint;
    for (let hours = -24; hours <= 24; hours += 6) {
      const at = now + hours * 60 * 60_000;
      if (at < from || at > to) continue;
      const place = x(at);
      context.textAlign = place > width - 28 ? "right" : place < gutter + 24 ? "left" : "center";
      context.fillText(hourLabel(hours), place, HEIGHT - FOOT / 2);
    }
  }

  $effect(() => {
    // Reading these here is what makes the chart redraw when they change.
    void [series, view, substanceId, width, ahead];
    draw();
  });

  $effect(() => {
    const observer = new ResizeObserver(([entry]) => (width = entry.contentRect.width));
    observer.observe(frame);
    return () => observer.disconnect();
  });

  let dragging: { x: number; ahead: number } | null = null;

  function grab(event: PointerEvent) {
    canvas.setPointerCapture(event.pointerId);
    dragging = { x: event.clientX, ahead };
  }

  function pull(event: PointerEvent) {
    if (!dragging) return;
    const perPixel = SPAN / Math.max(width, 1);
    ahead = Math.min(SPAN, Math.max(0, dragging.ahead + (dragging.x - event.clientX) * perPixel));
  }

  /** The future is somewhere to look, not somewhere to stay: let go and
   *  the chart comes back to now. */
  function release() {
    if (!dragging) return;
    dragging = null;
    const from = ahead;
    const started = performance.now();
    const ease = (t: number) => 1 - (1 - t) ** 3;
    const step = (at: number) => {
      const t = Math.min(1, (at - started) / 420);
      if (dragging) return;
      ahead = from * (1 - ease(t));
      if (t < 1) requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
  }
</script>

<div class="frame" bind:this={frame}>
  <canvas
    bind:this={canvas}
    style:height="{HEIGHT}px"
    onpointerdown={grab}
    onpointermove={pull}
    onpointerup={release}
    onpointercancel={release}
    aria-label="The last 24 hours. Drag left to see the day ahead."
  ></canvas>

  {#if view === "effect" && keys.length > 1}
    <div class="legend">
      {#each keys as substance (substance.id)}
        <button
          class={["key", { current: substance.id === substanceId }]}
          onclick={() => onpick(substance.id)}
        >
          <span class="dot" style:background={substance.color}></span>
          {substance.name}
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .frame {
    padding: 0 var(--page);
  }

  canvas {
    display: block;
    width: 100%;
    /* The drag is the chart's own; the page shouldn't scroll with it. */
    touch-action: none;
  }

  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding-top: 6px;
  }

  .key {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 3px 10px;
    border-radius: 999px;
    font-size: 13px;
    color: var(--ink-soft);
    background: var(--tile);
  }

  .key.current {
    color: var(--ink);
  }

  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
  }
</style>
