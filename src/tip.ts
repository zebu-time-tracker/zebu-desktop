import type { Directive } from 'vue';

// `v-tip="text"`: a tooltip that is there the moment the pointer is. The
// system's own (`title`) waits a second or more, too long for a number whose
// meaning is only in its tooltip. One element on <body>, so no scrolling list
// or `overflow: hidden` line cuts it off.
let tip: HTMLElement | null = null;
let owner: HTMLElement | null = null;
/** The row's own "Edit entry", put away meanwhile so two are never up at once. */
let quieted: { el: HTMLElement; title: string } | null = null;

const GAP = 5;
const EDGE = 6;

const place = (el: HTMLElement) => {
    if (!tip) return;
    const at = el.getBoundingClientRect();
    const left = Math.min(Math.max(EDGE, at.left + at.width / 2 - tip.offsetWidth / 2), innerWidth - tip.offsetWidth - EDGE);
    const above = at.top - tip.offsetHeight - GAP;
    tip.style.left = `${Math.round(left)}px`;
    tip.style.top = `${Math.round(above >= EDGE ? above : at.bottom + GAP)}px`;
};

const hide = () => {
    tip?.remove();
    tip = owner = null;
    if (quieted) quieted.el.title = quieted.title;
    quieted = null;
    removeEventListener('scroll', hide, true);
};

const show = (el: HTMLElement) => {
    hide();
    if (!el.dataset.tip) return;
    owner = el;
    tip = document.createElement('div');
    tip.className = 'tip';
    tip.textContent = el.dataset.tip;
    document.body.append(tip);
    place(el);
    const titled = el.closest<HTMLElement>('[title]');
    if (titled) {
        quieted = { el: titled, title: titled.title };
        titled.removeAttribute('title');
    }
    addEventListener('scroll', hide, true);
};

export const vTip: Directive<HTMLElement, string> = {
    mounted(el, { value }) {
        el.dataset.tip = value;
        el.addEventListener('mouseenter', () => show(el));
        el.addEventListener('mouseleave', hide);
    },
    // a running timer moves the number while it is being read
    updated(el, { value }) {
        el.dataset.tip = value;
        if (owner !== el || !tip || tip.textContent === value) return;
        tip.textContent = value;
        place(el);
    },
    beforeUnmount(el) {
        if (owner === el) hide();
    },
};
