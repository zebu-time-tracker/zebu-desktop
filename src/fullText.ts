import type { Directive } from 'vue';

// `v-full-text="name"`: a line cut short with "…" shows the whole of it on
// hover (issue 531: tasks named "DevOps Development - Overtime Weekend" and
// "… - Overtime Holiday" read the same once cut). Asked on each hover, so the
// tooltip appears only while the text does not fit; otherwise there is no
// title, and an ancestor's own tooltip ("Edit") shows as before.
const show = (el: HTMLElement) => {
    const text = (el.dataset.fullText ?? '').trim();
    // the text itself, a two-line clamp inside it, or a MiddleTruncate inside
    // it, cut short: across ("…" on one line) or down (past the second line)
    const cut = [el, ...el.querySelectorAll<HTMLElement>('.clamp2, .mt-head, .mt-whole')].some(
        (n) => n.scrollWidth > n.clientWidth + 1 || n.scrollHeight > n.clientHeight + 1,
    );
    if (text && cut) el.title = text;
    else el.removeAttribute('title');
};

export const vFullText: Directive<HTMLElement, string | null | undefined> = {
    mounted(el, { value }) {
        el.dataset.fullText = value ?? '';
        el.addEventListener('mouseenter', () => show(el));
    },
    updated(el, { value }) {
        el.dataset.fullText = value ?? '';
    },
};
