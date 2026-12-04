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

/** Two quick notes: rising for a trade that closed in profit, falling for one that closed at a loss. */
export function playClosedChime(win: boolean) {
  if (!ctx || ctx.state !== "running") return;
  const notes = win ? [880, 1318.5] : [659.3, 440];
  const start = ctx.currentTime;
  notes.forEach((freq, i) => {
    const at = start + i * 0.12;
    const osc = ctx!.createOscillator();
    const gain = ctx!.createGain();
    osc.type = "sine";
    osc.frequency.value = freq;
    gain.gain.setValueAtTime(0.0001, at);
    gain.gain.exponentialRampToValueAtTime(0.25, at + 0.01);
    gain.gain.exponentialRampToValueAtTime(0.0001, at + 0.25);
    osc.connect(gain).connect(ctx!.destination);
    osc.start(at);
    osc.stop(at + 0.26);
  });
}
