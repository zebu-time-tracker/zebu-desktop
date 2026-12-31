// A timer that starts leaves its row for the card above the list. Drawn in one
// frame that reads as the row vanishing, so everything travels from where it
// was: measure before the change, change, then play the difference.

export interface Places {
    list: number;
    rows: Map<string, { x: number; y: number; height: number; card: boolean }>;
}

const EASE = 'cubic-bezier(0.2, 0.8, 0.2, 1)';
const MS = 380;

/** Where a row's words are, which is what the eye follows: the card is padded differently. */
const wordsOf = (el: HTMLElement) => (el.querySelector('.entry-name') ?? el).getBoundingClientRect();

export const placesOf = (root: HTMLElement, list: HTMLElement): Places => ({
    list: list.getBoundingClientRect().top - list.scrollTop,
    rows: new Map(
        Array.from(root.querySelectorAll<HTMLElement>('[data-entry]')).map((el) => {
            const { left, top } = wordsOf(el);
            return [el.dataset.entry!, { x: left, y: top, height: el.offsetHeight, card: !list.contains(el) }];
        }),
    ),
});

/** Play the way from `before`. Only for a row that became the card: another day's list just appears. */
export const slideFrom = (before: Places, root: HTMLElement, list: HTMLElement, cardId: string | undefined) => {
    const from = cardId ? before.rows.get(cardId) : undefined;
    if (!from || from.card || document.hidden || matchMedia('(prefers-reduced-motion: reduce)').matches) return;

    // everything is measured before anything moves
    const after = placesOf(root, list);
    // The list moves as one, so that its own edge does not cut off rows on
    // their way; each row then moves by what is left.
    const listBy = before.list - after.list;
    const play = (el: HTMLElement, y: number) => {
        if (Math.abs(y) >= 1) el.animate([{ transform: `translateY(${y}px)` }, { transform: 'none' }], { duration: MS, easing: EASE });
    };

    play(list, listBy);
    for (const el of root.querySelectorAll<HTMLElement>('[data-entry]')) {
        const id = el.dataset.entry!;
        const was = before.rows.get(id);
        const is = after.rows.get(id)!;
        if (!was) continue;
        if (is.card) {
            // over the rows it passes, solid while it does, and as tall as the
            // row it was until its button has room to unfold
            const folded = Math.max(0, is.height - was.height);
            el.classList.add('sliding');
            const done = () => el.classList.remove('sliding');
            el.animate(
                [
                    { transform: `translate(${was.x - is.x}px, ${was.y - is.y}px)`, clipPath: `inset(0 0 ${folded}px 0 round 10px)` },
                    { transform: 'none', clipPath: 'inset(0 0 0 0 round 10px)' },
                ],
                { duration: MS, easing: EASE },
            ).finished.then(done, done);
        } else if (was.card) {
            // the timer it takes over from: back in its place once the way is clear
            el.animate([{ opacity: 0 }, { opacity: 0, offset: 0.4 }, { opacity: 1 }], { duration: MS });
        } else {
            play(el, was.y - is.y - listBy);
        }
    }
};
