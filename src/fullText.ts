import type { Directive } from 'vue';
import { hideTip, showTip } from './tip';

// `v-full-text="name"`: a line cut short with "…" shows the whole of it on
// hover (issue 531: tasks named "DevOps Development - Overtime Weekend" and
// "… - Overtime Holiday" read the same once cut). Asked on each hover, so the
// tooltip (the immediate one, tip.ts) appears only while the text does not fit;
// otherwise an ancestor's own tooltip ("Edit") shows as before.
const show = (el: HTMLElement) => {
    const text = (el.dataset.fullText ?? '').trim();
    // the text itself, a two-line clamp inside it, or a MiddleTruncate inside
    // it, cut short: across ("…" on one line) or down (past the second line)
    const cut = [el, ...el.querySelectorAll<HTMLElement>('.clamp2, .mt-head, .mt-whole')].some(
        (n) => n.scrollWidth > n.clientWidth + 1 || n.scrollHeight > n.clientHeight + 1,
    );
    if (cut) showTip(el, text);
};

export const vFullText: Directive<HTMLElement, string | null | undefined> = {
    mounted(el, { value }) {
        el.dataset.fullText = value ?? '';
        el.addEventListener('mouseenter', () => show(el));
        el.addEventListener('mouseleave', () => hideTip(el));
    },
    updated(el, { value }) {
        el.dataset.fullText = value ?? '';
    },
    beforeUnmount(el) {
        hideTip(el);
    },
};
