// The budget's symbol: a dotted slice as large as the part that is used, a
// whole circle once it is all gone.

const R = 7;
const C = 8;
/** A dash and its gap, about; adjusted so a whole number of them fits. */
const STEP = 3.4;
/** Smaller than this the slice would be a single line. */
const MIN = 6;

const n = (v: number) => String(Math.round(v * 100) / 100);

export const pie = (pct: number): { d: string; dash: string } => {
    const whole = pct >= 100;
    const turn = Math.min(1, Math.max(MIN, pct) / 100);
    const angle = turn * 2 * Math.PI;
    const length = R * angle + (whole ? 0 : 2 * R);
    const step = length / Math.round(length / STEP);
    const dash = `${n(step * 0.58)} ${n(step * 0.42)}`;
    if (whole) return { d: `M${C} ${C - R}A${R} ${R} 0 1 1 ${C} ${C + R}A${R} ${R} 0 1 1 ${C} ${C - R}Z`, dash };
    const x = n(C + R * Math.sin(angle));
    const y = n(C - R * Math.cos(angle));
    return { d: `M${C} ${C}V${C - R}A${R} ${R} 0 ${turn > 0.5 ? 1 : 0} 1 ${x} ${y}Z`, dash };
};
