// A short chime made with Web Audio, so the page needs no sound files.
// Browsers keep audio silent until the page has had a click or a key press, so the context is
// created on the first one and every chime after that plays.

let ctx: AudioContext | null = null;

function unlock() {
  ctx ??= new AudioContext();
  if (ctx.state === "suspended") void ctx.resume();
}

for (const type of ["pointerdown", "keydown"] as const) {
  window.addEventListener(type, unlock, { capture: true });
}

/**
 * Two quick notes: rising for a trade that closed in profit, falling for one that closed at a loss.
 * A browser may suspend the audio of a page in the background. Once the page has had a click, it
 * may resume it, so a suspended context is resumed first instead of being skipped.
 */
export function playClosedChime(win: boolean) {
  if (!ctx) {
    console.warn("[chime] no sound yet: click the page once to allow it");
    return;
  }
  if (ctx.state === "running") {
    chime(ctx, win);
    return;
  }
  const state = ctx.state;
  ctx.resume().then(
    () => chime(ctx!, win),
    (err) => console.warn(`[chime] audio was ${state} and could not resume`, err),
  );
}

function chime(ctx: AudioContext, win: boolean) {
  const notes = win ? [880, 1318.5] : [659.3, 440];
  const start = ctx.currentTime;
  notes.forEach((freq, i) => {
    const at = start + i * 0.12;
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = "sine";
    osc.frequency.value = freq;
    gain.gain.setValueAtTime(0.0001, at);
    gain.gain.exponentialRampToValueAtTime(0.25, at + 0.01);
    gain.gain.exponentialRampToValueAtTime(0.0001, at + 0.25);
    osc.connect(gain).connect(ctx.destination);
    osc.start(at);
    osc.stop(at + 0.26);
  });
}
