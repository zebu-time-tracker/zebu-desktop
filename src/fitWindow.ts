/**
 * The height the page's content needs, for the windows that are sized to it
 * (the idle prompt, Insights). <body> is the card itself, borders included;
 * documentElement.scrollHeight can never report less than the window it is
 * already in, so it could only ever make the window grow.
 */
export const contentHeight = (): number => Math.ceil(document.body.getBoundingClientRect().height);

/**
 * Call `measure` again when the window's width changes. WebKitGTK lays a hidden
 * window out at a narrower width than it was given: the text wraps, and the
 * height measured there is too tall. Height alone is left out, since that
 * change is the answer to the measurement. Returns the way to stop.
 */
export const onWidthChange = (measure: () => void, target: Pick<Window, 'innerWidth' | 'addEventListener' | 'removeEventListener'> = window): (() => void) => {
    let width = target.innerWidth;
    const resized = () => {
        if (target.innerWidth === width) return;
        width = target.innerWidth;
        measure();
    };
    target.addEventListener('resize', resized);
    return () => target.removeEventListener('resize', resized);
};
