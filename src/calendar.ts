// The month calendar's rules. Dates are YYYY-MM-DD strings throughout and
// months YYYY-MM: a day is a day whatever the clock's zone. Weeks start on
// Monday, as the server's do and the week strip shows.

const at = (date: string) => {
    const [y, m, d] = date.split('-').map(Number);
    return new Date(Date.UTC(y, m - 1, d));
};
const iso = (d: Date) => d.toISOString().slice(0, 10);

export const addDays = (date: string, days: number): string => {
    const d = at(date);
    d.setUTCDate(d.getUTCDate() + days);
    return iso(d);
};

export const addMonths = (month: string, months: number): string => {
    const d = at(`${month}-01`);
    d.setUTCMonth(d.getUTCMonth() + months);
    return iso(d).slice(0, 7);
};

export const weekStartOf = (date: string): string => addDays(date, -((at(date).getUTCDay() + 6) % 7));

/** The month's days in weeks of seven, null where a week runs into another month. */
export const monthGrid = (month: string): (string | null)[] => {
    const first = `${month}-01`;
    const next = `${addMonths(month, 1)}-01`;
    const cells: (string | null)[] = [];
    for (let day = weekStartOf(first); day < next || cells.length % 7; day = addDays(day, 1)) cells.push(day.slice(0, 7) === month ? day : null);
    return cells;
};

/** How strongly a day is tinted, 0 to 4: none, up to two hours, four, seven, more. */
export const heat = (minutes: number): 0 | 1 | 2 | 3 | 4 => (minutes <= 0 ? 0 : minutes <= 120 ? 1 : minutes <= 240 ? 2 : minutes <= 420 ? 3 : 4);
